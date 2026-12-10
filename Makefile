PREFIX ?= /usr/local
DESTDIR ?=
BINDIR = $(DESTDIR)$(PREFIX)/bin
UNITDIR ?= $(DESTDIR)/etc/systemd/system
USERUNITDIR ?= $(DESTDIR)/etc/systemd/user
APPDIR = $(DESTDIR)$(PREFIX)/share/applications
ICONDIR = $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps

.PHONY: build install install-files update uninstall uninstall-files test

build:
	cargo build --release --workspace

test:
	cargo test --workspace

# Build, install and (re)start everything. Run as yourself: it asks for sudo
# where needed. Works for a first install and for upgrades. With DESTDIR set
# (packaging), it only copies the files: run `make build` first.
install:
ifeq ($(DESTDIR),)
	@if [ "$$(id -u)" = 0 ]; then echo "Run 'make install' as yourself, without sudo." >&2; exit 1; fi
	$(MAKE) build
	sudo $(MAKE) install-files PREFIX=$(PREFIX)
	sudo systemctl daemon-reload
	sudo systemctl enable tuffglowd
	sudo systemctl restart tuffglowd
	systemctl --user daemon-reload
	@# Restarts the ambient helper only if it's running, so it uses the new binary.
	systemctl --user try-restart tuffglow-ambient.service
	@echo
	@echo "TuffGlow is installed and running. Reopen the app if it's open."
else
	$(MAKE) install-files
endif

update: install

# Copies the built files into place. Needs root unless DESTDIR is set.
install-files:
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

# Stops and removes everything. Run as yourself: it asks for sudo where needed.
uninstall:
ifeq ($(DESTDIR),)
	@if [ "$$(id -u)" = 0 ]; then echo "Run 'make uninstall' as yourself, without sudo." >&2; exit 1; fi
	-systemctl --user stop tuffglow-ambient.service 2>/dev/null
	sudo $(MAKE) uninstall-files PREFIX=$(PREFIX)
	sudo systemctl daemon-reload
	systemctl --user daemon-reload
	@echo
	@echo "TuffGlow is uninstalled."
else
	$(MAKE) uninstall-files
endif

# Removes the installed files. Needs root unless DESTDIR is set.
uninstall-files:
	[ -n "$(DESTDIR)" ] || systemctl disable --now tuffglowd 2>/dev/null || true
	[ -n "$(DESTDIR)" ] || systemctl --global disable tuffglow-ambient.service 2>/dev/null || true
	rm -f $(BINDIR)/tuffglowd $(BINDIR)/tuffglow $(BINDIR)/tuffglow-gui $(BINDIR)/tuffglow-ambient
	rm -f $(UNITDIR)/tuffglowd.service $(USERUNITDIR)/tuffglow-ambient.service
	rm -f $(APPDIR)/tuffglow.desktop $(ICONDIR)/tuffglow.svg
