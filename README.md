<p align="center">
  <img src="dist/tuffglow.svg" alt="TuffGlow logo" width="128">
</p>

<h1 align="center">TuffGlow</h1>

<p align="center">
  Keyboard RGB control for ASUS TUF Gaming laptops on Linux, with a desktop app and a
  command-line tool.
</p>

| Light | Dark |
| --- | --- |
| ![Light theme](docs/light.png) | ![Dark theme](docs/dark.png) |

## Features

- **Effects:** Static, Breathing, Color Cycle, Strobe, and Ambient (follows your screen)
- **Color:** any RGB color
- **Speed:** slow, medium, fast
- **Brightness:** off, low, medium, high (Fn keys stay in sync)
- **When it's lit:** boot, awake, sleep, shutdown

## Install

### Dependencies

- [Rust](https://rustup.rs) (via rustup)
- git, a C compiler and `pkg-config`
- fontconfig, freetype, libxkbcommon, wayland, libx11, libxcb, vulkan loader
- systemd

### Steps

```sh
git clone https://github.com/rd6260/tuffglow.git
cd tuffglow
make install
```

Run it as yourself, not with sudo. It asks for your password when it needs it.

Then launch **TuffGlow** from your app launcher, or run `tuffglow` in a terminal.

### Updating

```sh
cd tuffglow
git pull
make install
```

### Uninstalling

```sh
make uninstall
```

## App

Open **TuffGlow** from your launcher, or run `tuffglow-gui`.

On Hyprland, to float it at its designed size:

```lua
hl.window_rule({ name = "tuffglow", match = { class = "tuffglow" }, float = true, size = "1000 800" })
```

## Command line

```sh
tuffglow                                   # show the current lighting
tuffglow effect breathing --color cyan --speed slow
tuffglow color '#ff5500'
tuffglow speed fast
tuffglow brightness up                     # off | low | medium | high | up | down
tuffglow off / tuffglow on                 # on restores the previous brightness
tuffglow toggle                            # flip between off and on
tuffglow power --sleep off --shutdown off
tuffglow ambient on                        # follow the screen (--monitor HDMI-A-1)
tuffglow ambient off
tuffglow colors                            # list named colors
```

Colors can be `#rrggbb`, `#rgb`, `r,g,b` or a name like `red`, `teal` or `violet`.

## Ambient mode

The keyboard takes on the most prominent color on your screen. Turn it on from the
Ambient tile in the app or with `tuffglow ambient on`. It keeps running after you close
the app and resumes after you log in again.

Works on wlroots compositors (Hyprland, Sway, etc.).
