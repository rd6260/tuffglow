PREFIX ?= /usr/local
DESTDIR ?=
BINDIR = $(DESTDIR)$(PREFIX)/bin
UNITDIR ?= $(DESTDIR)/etc/systemd/system
APPDIR = $(DESTDIR)$(PREFIX)/share/applications
ICONDIR = $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps

.PHONY: build install uninstall test

build:
	cargo build --release --workspace

test:
	cargo test --workspace

# Run `make build` as yourself first, then `sudo make install`.
install:
	install -Dm755 target/release/tuffglowd $(BINDIR)/tuffglowd
	install -Dm755 target/release/tuffglow $(BINDIR)/tuffglow
	install -Dm755 target/release/tuffglow-gui $(BINDIR)/tuffglow-gui
	install -d $(UNITDIR)
	sed 's|/usr/local/bin|$(PREFIX)/bin|' dist/tuffglowd.service > $(UNITDIR)/tuffglowd.service
	chmod 644 $(UNITDIR)/tuffglowd.service
	install -Dm644 dist/tuffglow.desktop $(APPDIR)/tuffglow.desktop
	install -Dm644 dist/tuffglow.svg $(ICONDIR)/tuffglow.svg
	@echo
	@echo "Now start the daemon: sudo systemctl daemon-reload && sudo systemctl enable --now tuffglowd"

uninstall:
	-systemctl disable --now tuffglowd 2>/dev/null
	rm -f $(BINDIR)/tuffglowd $(BINDIR)/tuffglow $(BINDIR)/tuffglow-gui
	rm -f $(UNITDIR)/tuffglowd.service
	rm -f $(APPDIR)/tuffglow.desktop $(ICONDIR)/tuffglow.svg
