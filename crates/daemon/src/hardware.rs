//! The keyboard backlight as exposed by the `asus-nb-wmi` driver under
//! `/sys/class/leds/asus::kbd_backlight`.
//!
//! - `kbd_rgb_mode`  (write-only): `cmd mode red green blue speed`
//! - `kbd_rgb_state` (write-only): `cmd boot awake sleep shutdown`
//! - `brightness`, `max_brightness`: 0..=3
//! - `brightness_hw_changed`: updated (and pollable) when Fn keys change brightness
//!
//! For both write-only attributes, `cmd` 0 applies the setting and 1 also
//! saves it in firmware so it survives a reboot.

use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tuffglow_core::{Brightness, Lighting, PowerStates};

pub const DEFAULT_LED_DIR: &str = "/sys/class/leds/asus::kbd_backlight";

pub struct Keyboard {
    dir: PathBuf,
}

impl Keyboard {
    /// Opens the keyboard LED directory and checks it is the RGB-capable one.
    pub fn open(dir: &Path) -> io::Result<Keyboard> {
        for attribute in ["kbd_rgb_mode", "brightness"] {
            if !dir.join(attribute).exists() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!(
                        "{} not found: is this an ASUS TUF laptop with the asus-nb-wmi driver loaded?",
                        dir.join(attribute).display()
                    ),
                ));
            }
        }
        Ok(Keyboard { dir: dir.to_owned() })
    }

    pub fn set_lighting(&self, lighting: &Lighting, save: bool) -> io::Result<()> {
        let c = lighting.color;
        self.write(
            "kbd_rgb_mode",
            &format!(
                "{} {} {} {} {} {}",
                save as u8,
                lighting.effect.mode_id(),
                c.r,
                c.g,
                c.b,
                lighting.speed.driver_value()
            ),
        )
    }

    pub fn set_power(&self, power: &PowerStates, save: bool) -> io::Result<()> {
        self.write(
            "kbd_rgb_state",
            &format!(
                "{} {} {} {} {}",
                save as u8, power.boot as u8, power.awake as u8, power.sleep as u8, power.shutdown as u8
            ),
        )
    }

    pub fn brightness(&self) -> io::Result<Brightness> {
        let raw = fs::read_to_string(self.dir.join("brightness"))?;
        let level = raw.trim().parse::<u8>().map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, format!("bad brightness value {raw:?}"))
        })?;
        Ok(Brightness::from_level(level))
    }

    pub fn set_brightness(&self, brightness: Brightness) -> io::Result<()> {
        self.write("brightness", &brightness.level().to_string())
    }

    /// Whether this process may write the power states (normally root only).
    pub fn can_set_power(&self) -> bool {
        writable(&self.dir.join("kbd_rgb_state"))
    }

    pub fn brightness_watcher(&self) -> BrightnessWatcher {
        BrightnessWatcher {
            file: File::open(self.dir.join("brightness_hw_changed")).ok(),
        }
    }

    fn write(&self, attribute: &str, value: &str) -> io::Result<()> {
        let path = self.dir.join(attribute);
        // Truncating is what `echo value > attribute` does; sysfs ignores it.
        let mut file = OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&path)
            .map_err(|err| annotate(err, &path))?;
        file.write_all(value.as_bytes())
            .map_err(|err| annotate(err, &path))
    }
}

pub struct BrightnessWatcher {
    file: Option<File>,
}

impl BrightnessWatcher {
    /// Blocks until the brightness may have changed: either the firmware
    /// signalled a hardware change (Fn keys) or `timeout` passed.
    pub fn wait(&mut self, timeout: Duration) {
        let Some(file) = &mut self.file else {
            std::thread::sleep(timeout);
            return;
        };
        // sysfs needs the attribute read before each poll to arm the notification.
        let mut scratch = String::new();
        if file.seek(SeekFrom::Start(0)).is_err() || file.read_to_string(&mut scratch).is_err() {
            // The attribute reads as an error until the first hardware change on
            // some firmware; fall back to polling.
            std::thread::sleep(timeout);
            return;
        }
        let mut fds = libc::pollfd {
            fd: file.as_raw_fd(),
            events: libc::POLLPRI | libc::POLLERR,
            revents: 0,
        };
        // SAFETY: `fds` is a valid pollfd for the duration of the call.
        unsafe { libc::poll(&mut fds, 1, timeout.as_millis() as libc::c_int) };
    }
}

fn writable(path: &Path) -> bool {
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `c_path` is a valid NUL-terminated string.
    unsafe { libc::access(c_path.as_ptr(), libc::W_OK) == 0 }
}

fn annotate(err: io::Error, path: &Path) -> io::Error {
    let hint = if err.kind() == io::ErrorKind::PermissionDenied {
        " (tuffglowd needs to run as root)"
    } else {
        ""
    };
    io::Error::new(err.kind(), format!("writing {}: {err}{hint}", path.display()))
}

/// The laptop model from DMI, e.g. "ASUS TUF Gaming A15 FA506ICB".
pub fn model_name() -> String {
    let product = fs::read_to_string("/sys/class/dmi/id/product_name").unwrap_or_default();
    // DMI repeats the board name after an underscore: "... FA506ICB_FA506ICB".
    let name = product.trim().split('_').next().unwrap_or_default().trim();
    if name.is_empty() {
        "ASUS TUF laptop".to_owned()
    } else {
        name.to_owned()
    }
}
