PREFIX ?= /usr/local
DESTDIR ?=
BINDIR = $(DESTDIR)$(PREFIX)/bin
UNITDIR ?= $(DESTDIR)/etc/systemd/system
USERUNITDIR ?= $(DESTDIR)/etc/systemd/user
APPDIR = $(DESTDIR)$(PREFIX)/share/applications
ICONDIR = $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps

.PHONY: build install update uninstall test

build:
	cargo build --release --workspace

test:
	cargo test --workspace

# Run `make build` as yourself first, then `sudo make install`.
install:
	install -Dm755 target/release/tuffglowd $(BINDIR)/tuffglowd
	install -Dm755 target/release/tuffglow $(BINDIR)/tuffglow
	install -Dm755 target/release/tuffglow-gui $(BINDIR)/tuffglow-gui
	install -Dm755 target/release/tuffglow-ambient $(BINDIR)/tuffglow-ambient
	install -d $(UNITDIR) $(USERUNITDIR)
	sed 's|/usr/local/bin|$(PREFIX)/bin|' dist/tuffglowd.service > $(UNITDIR)/tuffglowd.service
	sed 's|/usr/local/bin|$(PREFIX)/bin|' dist/tuffglow-ambient.service > $(USERUNITDIR)/tuffglow-ambient.service
	chmod 644 $(UNITDIR)/tuffglowd.service $(USERUNITDIR)/tuffglow-ambient.service
	@# Lets ambient mode resume at login; the unit skips itself when it's off.
	[ -n "$(DESTDIR)" ] || systemctl --global enable tuffglow-ambient.service
	install -Dm644 dist/tuffglow.desktop $(APPDIR)/tuffglow.desktop
	install -Dm644 dist/tuffglow.svg $(ICONDIR)/tuffglow.svg
	@echo
	@echo "Now (re)start the daemon: sudo systemctl daemon-reload && sudo systemctl enable --now tuffglowd && sudo systemctl restart tuffglowd"
	@echo "Then, as yourself (no sudo), so your session sees the ambient helper: systemctl --user daemon-reload"

# Build, install and restart everything. Run as yourself: it asks for sudo
# where needed. Works for a first install too.
update:
	@if [ "$$(id -u)" = 0 ]; then echo "Run 'make update' as yourself, without sudo." >&2; exit 1; fi
	$(MAKE) build
	sudo $(MAKE) install PREFIX=$(PREFIX) DESTDIR=$(DESTDIR) > /dev/null
	sudo systemctl daemon-reload
	sudo systemctl enable tuffglowd
	sudo systemctl restart tuffglowd
	systemctl --user daemon-reload
	@# Restarts the ambient helper only if it's running, so it uses the new binary.
	systemctl --user try-restart tuffglow-ambient.service
	@echo
	@echo "TuffGlow is installed and running. Reopen the app if it's open."

uninstall:
	-systemctl disable --now tuffglowd 2>/dev/null
	-systemctl --global disable tuffglow-ambient.service 2>/dev/null
	rm -f $(BINDIR)/tuffglowd $(BINDIR)/tuffglow $(BINDIR)/tuffglow-gui $(BINDIR)/tuffglow-ambient
	rm -f $(UNITDIR)/tuffglowd.service $(USERUNITDIR)/tuffglow-ambient.service
	rm -f $(APPDIR)/tuffglow.desktop $(ICONDIR)/tuffglow.svg
