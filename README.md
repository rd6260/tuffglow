# TuffGlow

Keyboard lighting control for the **ASUS TUF Gaming A15 (FA506ICB)** on Linux: a
small root daemon that owns the hardware, a command-line tool, and a GPUI desktop app
with light and dark themes.

| Light | Dark |
| --- | --- |
| ![Light theme](docs/light.png) | ![Dark theme](docs/dark.png) |

## What it controls

Everything the laptop's single-zone RGB keyboard exposes through the `asus-nb-wmi`
driver (`/sys/class/leds/asus::kbd_backlight`):

| Feature | Options | Hardware interface |
| --- | --- | --- |
| Effect | Static, Breathing, Color Cycle, Strobe | `kbd_rgb_mode` (modes 0, 1, 2, 10) |
| Color | any 24-bit RGB (Static, Breathing, Strobe) | `kbd_rgb_mode` |
| Speed | Slow, Medium, Fast (all effects except Static) | `kbd_rgb_mode` |
| Brightness | Off, Low, Medium, High | `brightness` (0–3) |
| When it's lit | Boot, Awake, Sleep, Shutdown, each on or off | `kbd_rgb_state` |
| Ambient | follows the most prominent color on a screen | `kbd_rgb_mode`, Static, unsaved |

Brightness changes made with the Fn keys show up live in the app and CLI.

## How it fits together

```
 tuffglow (CLI) ─┐                          ┌─ kbd_rgb_mode
                 ├─ /run/tuffglow/tuffglow.sock ─ tuffglowd (root) ─┼─ kbd_rgb_state
 tuffglow-gui  ──┘                          └─ brightness, brightness_hw_changed
```

- **`tuffglowd`** is the only thing that touches the hardware. It needs root because
  `kbd_rgb_state` is root-only. `kbd_rgb_mode` is write-only, so the current mode can't
  be read back. The daemon remembers what it last applied in
  `/var/lib/tuffglow/state.json` and applies it again on start.
- **`tuffglow`** and **`tuffglow-gui`** are clients. Any number can be connected, and each
  one sees changes made by the others immediately.
- **`tuffglow-ambient`** runs only while ambient mode is on (see [Ambient mode](#ambient-mode)).

Settings are saved to the keyboard firmware (the driver's `cmd = 1`), so they survive a
reboot even without the daemon. While you drag in the color picker, the app sends
unsaved previews (`cmd = 0`) and saves once when you let go.

## Install

Building needs Rust 1.100 or newer. `rust-toolchain.toml` selects it automatically if you
use rustup.

```sh
make build                 # as yourself
sudo make install          # binaries to /usr/local/bin, plus the systemd unit and the desktop entry
sudo systemctl daemon-reload
sudo systemctl enable --now tuffglowd
```

Or do all of that, and the steps below, in one go: run `make update` as yourself (no
sudo). It builds, installs with sudo, restarts the daemon, reloads your session's systemd
and restarts the ambient helper if it's running. Use it for upgrades as well.

If you install by hand, when upgrading run `sudo systemctl restart tuffglowd` afterwards
so the new daemon is the one running. After the first install, also run
`systemctl --user daemon-reload` as yourself (no sudo), so your session picks up the
ambient helper's unit without logging out.

`sudo make uninstall` removes it all again. `PREFIX` and `DESTDIR` work as usual.

The socket is created with mode `666`, which lets every local user change the lighting.
To limit it to a group, add `--socket-mode 660` to `ExecStart` in the unit and set the
socket's group with a drop-in.

## Command line

```sh
tuffglow                                   # show the current lighting
tuffglow effect breathing --color cyan --speed slow
tuffglow effect color-cycle --speed fast
tuffglow color '#ff5500'                   # keep the effect, change the color
tuffglow speed slow
tuffglow brightness up                     # off | low | medium | high | 0-3 | up | down
tuffglow off / tuffglow on
tuffglow power --sleep off --shutdown off  # when the keyboard is lit
tuffglow watch                             # print every change as it happens (--json available)
tuffglow status --json
tuffglow colors                            # list the named colors
tuffglow ambient on                        # follow the screen (--monitor HDMI-A-1 to pick one)
tuffglow ambient monitors                  # the screens it can follow
tuffglow ambient off                       # back to the saved effect
```

A color can be `#rrggbb`, `#rgb`, `r,g,b` or a name: red, orange, amber, yellow, lime,
green, teal, cyan, blue, violet, magenta, pink, white.

## The app

`tuffglow-gui`, or TuffGlow in your launcher. The theme follows the system's light/dark
setting (read through the XDG desktop portal) unless you pick one in the top-right
corner. That choice is kept in `~/.config/tuffglow/gui.json`.

In the hex field, click and type a color. Enter applies it, Escape goes back to the
previous color, and Ctrl+V pastes a hex value or a color name.

On Hyprland the window class is `tuffglow`. To float it at its designed size:

```lua
hl.window_rule({ name = "tuffglow", match = { class = "tuffglow" }, float = true, size = "1000 800" })
```

## Ambient mode

Ambient is the fifth effect: the keyboard takes on the most prominent color on your
screen. Turn it on with the Ambient tile in the app or `tuffglow ambient on`. If more than
one monitor is connected, the app shows a Screen picker for the monitor to follow.

Reading the screen has to happen inside your graphical session, which the root daemon
can't do. A small helper, `tuffglow-ambient`, does it as a systemd user service:

- Turning ambient on starts `tuffglow-ambient.service`. Turning it off, or choosing any
  other effect, makes the helper exit. Nothing runs while ambient mode is off.
- It keeps running when the app is closed. If ambient mode was on when you logged out, it
  resumes at the next login. `make install` enables the service for all users, and it
  checks `tuffglow ambient is-enabled` and skips itself when ambient mode is off.
- About 10 times a second, the helper captures a small sample of the screen through
  wlr-screencopy (Hyprland, Sway and other wlroots compositors). It picks the dominant
  hue, weighted toward vivid colors, so a colorful window wins over a gray desktop. The
  keyboard then glides to that color at 30 frames a second. Small flickers are ignored,
  and nothing is written while the color holds steady.
- While the brightness is Off, the helper stops capturing and waits. When the lights come
  back on (from the app, the CLI or the Fn keys), it jumps straight to the screen's
  current color.
- Ambient colors are unsaved writes (`cmd = 0`). When ambient mode ends, the daemon
  restores the effect you had before. That effect is also what the firmware shows after
  a reboot.

The helper logs to the journal: `journalctl --user -u tuffglow-ambient`.

## Protocol

Newline-delimited JSON on the unix socket. Send one request per line and get one reply per
line. Every reply is either the full status or an error:

```sh
$ echo '{"request":"set_lighting","lighting":{"effect":"static","color":"#00ff88","speed":"medium"}}' \
    | socat - UNIX-CONNECT:/run/tuffglow/tuffglow.sock
{"type":"status","version":"0.1.0","model":"ASUS TUF Gaming A15 FA506ICB","power_control":true,"state":{...}}
```

Requests are `status`, `set_lighting` (with an optional `"preview": true` for unsaved
changes), `set_brightness`, `set_power`, `set_ambient` and `subscribe`. The ambient helper
also uses `ambient_helper` and `ambient_color`. After `subscribe`, the
connection receives a status line now and another one after every change.
`crates/core/src/protocol.rs` has the exact types.

## Development

```
crates/core     shared types, protocol and the blocking client
crates/daemon   tuffglowd
crates/cli      tuffglow
crates/gui      tuffglow-gui (GPUI)
```

```sh
cargo test --workspace     # includes GUI interaction tests that run headless
```

The daemon also runs without root, as long as your user can write `kbd_rgb_mode` and
`brightness`. Only the "Lit when" settings need root. Without root it listens on
`$XDG_RUNTIME_DIR/tuffglow.sock`, which the clients also check:

```sh
cargo run -p tuffglowd &
cargo run -p tuffglow-gui
```

To work without touching the keyboard, point the daemon at a fake LED directory. It
needs empty `kbd_rgb_mode` and `kbd_rgb_state` files and a `brightness` file containing
a number:

```sh
export TUFFGLOW_SOCKET=/tmp/tg.sock
cargo run -p tuffglowd -- --led-dir /tmp/fake-led --state /tmp/tg-state.json
```

## Fonts

The app bundles the Inter typeface, which is under the SIL Open Font License (see
`crates/gui/assets/fonts/Inter-LICENSE.txt`).
