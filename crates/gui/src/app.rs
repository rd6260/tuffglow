//! The window's state and its interactions with the daemon. Rendering lives
//! in `ui.rs`.

use crate::ipc::{Commands, Event};
use crate::theme::{Preferences, Theme, ThemeMode};
use gpui::{
    Bounds, ClipboardItem, Context, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, Subscription, Task, Window,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use tuffglow_core::protocol::{Request, Status};
use tuffglow_core::{Ambient, Brightness, Effect, Lighting, Monitor, PowerStates, Rgb, Speed};

/// How long remote updates are ignored for a setting after changing it here,
/// so echoes of our own earlier requests don't make the controls jump back.
const ECHO_WINDOW: Duration = Duration::from_millis(600);
const TOAST_DURATION: Duration = Duration::from_secs(5);
/// How long the helper gets to connect before the window says it isn't running.
pub const HELPER_GRACE: Duration = Duration::from_secs(4);

pub enum Connection {
    Connecting,
    Connected,
    Offline(SharedString),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Drag {
    SaturationValue,
    Hue,
}

pub struct HexField {
    pub focus: FocusHandle,
    /// The text being typed, while the field has focus.
    pub editing: Option<String>,
    /// The next character typed replaces the whole text.
    pub replace: bool,
    /// The color when editing started, restored on cancel.
    pub original: Rgb,
}

pub struct Tuffglow {
    pub commands: Commands,
    pub connection: Connection,
    /// The last status the daemon reported.
    pub status: Option<Status>,

    // What the controls show. These lead the daemon while requests are in
    // flight.
    pub lighting: Lighting,
    pub brightness: Brightness,
    pub power: PowerStates,
    /// The picker position. Kept separately from the RGB color so hue
    /// survives dragging through black or white.
    pub hsv: (f32, f32, f32),
    pub ambient: Ambient,
    /// When ambient mode was last turned on here, to give the helper time to start.
    pub ambient_since: Option<Instant>,

    pub drag: Option<Drag>,
    pub sv_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub hue_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub hex: HexField,

    lighting_echo_until: Instant,
    brightness_echo_until: Instant,
    power_echo_until: Instant,
    ambient_echo_until: Instant,

    pub started: Instant,
    pub preferences: Preferences,
    pub toast: Option<SharedString>,
    toast_generation: u64,

    _tasks: Vec<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Tuffglow {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        commands: Commands,
        events: async_channel::Receiver<Event>,
    ) -> Self {
        let listen = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this.update(cx, |this, cx| this.on_event(event, cx)).is_err() {
                    break;
                }
            }
        });

        let focus = cx.focus_handle();
        let blur = cx.on_blur(&focus, window, |this, _, cx| this.finish_hex(true, cx));
        let appearance = cx.observe_window_appearance(window, |_, _, cx| cx.notify());

        let lighting = Lighting::default();
        let now = Instant::now();
        Tuffglow {
            commands,
            connection: Connection::Connecting,
            status: None,
            lighting,
            brightness: Brightness::default(),
            power: PowerStates::default(),
            hsv: lighting.color.to_hsv(),
            ambient: Ambient::default(),
            ambient_since: None,
            drag: None,
            sv_bounds: Rc::default(),
            hue_bounds: Rc::default(),
            hex: HexField {
                focus,
                editing: None,
                replace: false,
                original: lighting.color,
            },
            lighting_echo_until: now,
            brightness_echo_until: now,
            power_echo_until: now,
            ambient_echo_until: now,
            started: now,
            preferences: Preferences::load(),
            toast: None,
            toast_generation: 0,
            _tasks: vec![listen],
            _subscriptions: vec![blur, appearance],
        }
    }

    pub fn theme(&self, window: &Window) -> Theme {
        Theme::resolve(self.preferences.theme, window.appearance())
    }

    pub fn power_control(&self) -> bool {
        self.status.as_ref().is_some_and(|status| status.power_control)
    }

    /// Whether the color controls apply to what the keyboard shows.
    pub fn color_enabled(&self) -> bool {
        !self.ambient.enabled && self.lighting.effect.uses_color()
    }

    pub fn speed_enabled(&self) -> bool {
        !self.ambient.enabled && self.lighting.effect.uses_speed()
    }

    /// Monitors the helper reported, if any.
    pub fn monitors(&self) -> &[Monitor] {
        self.status
            .as_ref()
            .map(|status| status.ambient.monitors.as_slice())
            .unwrap_or_default()
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Status(status) => {
                let now = Instant::now();
                let state = status.state;
                if self.drag.is_none() && self.hex.editing.is_none() && now >= self.lighting_echo_until
                {
                    self.show_lighting(state.lighting);
                }
                if now >= self.brightness_echo_until {
                    self.brightness = state.brightness;
                }
                if now >= self.power_echo_until {
                    self.power = state.power;
                }
                if now >= self.ambient_echo_until {
                    if status.ambient.settings.enabled && !self.ambient.enabled {
                        // Turned on elsewhere: the helper is starting.
                        self.helper_starting(cx);
                    }
                    self.ambient = status.ambient.settings.clone();
                }
                self.status = Some(status);
                self.connection = Connection::Connected;
            }
            Event::Disconnected(reason) => {
                self.connection = Connection::Offline(reason.into());
                self.drag = None;
            }
            Event::Error(message) => {
                // Go back to what the daemon last confirmed.
                if let Some(status) = &self.status {
                    let state = status.state;
                    let ambient = status.ambient.settings.clone();
                    self.show_lighting(state.lighting);
                    self.brightness = state.brightness;
                    self.power = state.power;
                    self.ambient = ambient;
                }
                self.show_toast(message, cx);
            }
        }
        cx.notify();
    }

    /// Shows a lighting state from the daemon, keeping the picker's hue and
    /// saturation when the color didn't actually change.
    fn show_lighting(&mut self, lighting: Lighting) {
        let (h, s, v) = self.hsv;
        if Rgb::from_hsv(h, s, v) != lighting.color {
            self.hsv = lighting.color.to_hsv();
        }
        self.lighting = lighting;
    }

    fn show_toast(&mut self, message: String, cx: &mut Context<Self>) {
        self.toast = Some(message.into());
        self.toast_generation += 1;
        let generation = self.toast_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TOAST_DURATION).await;
            let _ = this.update(cx, |this, cx| {
                if this.toast_generation == generation {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn dismiss_toast(&mut self, cx: &mut Context<Self>) {
        self.toast = None;
        cx.notify();
    }

    // Changing settings.

    pub fn set_lighting(&mut self, lighting: Lighting, preview: bool, cx: &mut Context<Self>) {
        self.lighting = lighting;
        self.lighting_echo_until = Instant::now() + ECHO_WINDOW;
        self.commands.send(Request::SetLighting { lighting, preview });
        if self.ambient.enabled {
            // The daemon ends ambient mode for any lighting change.
            self.ambient.enabled = false;
            self.ambient_echo_until = Instant::now() + ECHO_WINDOW;
            self.commands.stop_helper();
        }
        cx.notify();
    }

    pub fn start_ambient(&mut self, cx: &mut Context<Self>) {
        self.ambient.enabled = true;
        self.helper_starting(cx);
        self.ambient_echo_until = Instant::now() + ECHO_WINDOW;
        self.commands.send(Request::SetAmbient {
            enabled: true,
            monitor: self.ambient.monitor.clone(),
        });
        self.commands.start_helper();
        cx.notify();
    }

    /// Starts the helper again, e.g. after it failed.
    pub fn restart_helper(&mut self, cx: &mut Context<Self>) {
        self.helper_starting(cx);
        self.commands.start_helper();
        cx.notify();
    }

    /// Gives the helper time to connect, then redraws so a helper that never
    /// came up is reported.
    fn helper_starting(&mut self, cx: &mut Context<Self>) {
        self.ambient_since = Some(Instant::now());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HELPER_GRACE).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    pub fn follow_monitor(&mut self, name: String, cx: &mut Context<Self>) {
        self.ambient.monitor = Some(name.clone());
        self.ambient_echo_until = Instant::now() + ECHO_WINDOW;
        self.commands.send(Request::SetAmbient {
            enabled: self.ambient.enabled,
            monitor: Some(name),
        });
        cx.notify();
    }

    pub fn set_effect(&mut self, effect: Effect, cx: &mut Context<Self>) {
        let lighting = Lighting {
            effect,
            ..self.lighting
        };
        self.set_lighting(lighting, false, cx);
    }

    pub fn set_speed(&mut self, speed: Speed, cx: &mut Context<Self>) {
        let lighting = Lighting {
            speed,
            ..self.lighting
        };
        self.set_lighting(lighting, false, cx);
    }

    pub fn set_color(&mut self, color: Rgb, preview: bool, cx: &mut Context<Self>) {
        let (h, s, v) = self.hsv;
        if Rgb::from_hsv(h, s, v) != color {
            self.hsv = color.to_hsv();
        }
        let lighting = Lighting {
            color,
            ..self.lighting
        };
        self.set_lighting(lighting, preview, cx);
    }

    fn set_hsv(&mut self, hsv: (f32, f32, f32), preview: bool, cx: &mut Context<Self>) {
        self.hsv = hsv;
        let lighting = Lighting {
            color: Rgb::from_hsv(hsv.0, hsv.1, hsv.2),
            ..self.lighting
        };
        self.set_lighting(lighting, preview, cx);
    }

    pub fn set_brightness(&mut self, brightness: Brightness, cx: &mut Context<Self>) {
        self.brightness = brightness;
        self.brightness_echo_until = Instant::now() + ECHO_WINDOW;
        self.commands.send(Request::SetBrightness { brightness });
        cx.notify();
    }

    pub fn set_power(&mut self, power: PowerStates, cx: &mut Context<Self>) {
        self.power = power;
        self.power_echo_until = Instant::now() + ECHO_WINDOW;
        self.commands.send(Request::SetPower { power });
        cx.notify();
    }

    pub fn set_theme(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        self.preferences.theme = mode;
        self.preferences.save();
        cx.notify();
    }

    // The color picker. While dragging, the window reports every pointer
    // event to the view (see `ui::drag_tracker`), so a drag continues outside
    // the area it started in and even outside the window.

    pub fn start_drag(&mut self, drag: Drag, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if !self.color_enabled() {
            return;
        }
        self.drag = Some(drag);
        self.drag_to(event.position, true, cx);
    }

    pub fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.drag.is_none() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            // The button was released somewhere we didn't hear about.
            self.end_drag(event.position, cx);
            return;
        }
        self.drag_to(event.position, true, cx);
    }

    pub fn on_mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.drag.is_some() && event.button == MouseButton::Left {
            self.end_drag(event.position, cx);
        }
    }

    fn end_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.drag_to(position, false, cx);
        self.drag = None;
    }

    fn drag_to(&mut self, position: Point<Pixels>, preview: bool, cx: &mut Context<Self>) {
        let fraction = |bounds: Bounds<Pixels>| {
            let x = f32::from(position.x - bounds.origin.x) / f32::from(bounds.size.width).max(1.0);
            let y = f32::from(position.y - bounds.origin.y) / f32::from(bounds.size.height).max(1.0);
            (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
        };
        let (h, s, v) = self.hsv;
        let hsv = match self.drag {
            Some(Drag::SaturationValue) => {
                let (x, y) = fraction(self.sv_bounds.get());
                (h, x, 1.0 - y)
            }
            Some(Drag::Hue) => {
                let (x, _) = fraction(self.hue_bounds.get());
                // Keep 360 from wrapping back to red at the right end.
                (x * 359.9, s, v)
            }
            None => return,
        };
        if hsv != self.hsv || !preview {
            self.set_hsv(hsv, preview, cx);
        }
    }

    // The hex field.

    pub fn focus_hex(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.color_enabled() {
            return;
        }
        window.focus(&self.hex.focus, cx);
        if self.hex.editing.is_none() {
            self.hex.editing = Some(hex_digits(self.lighting.color));
            self.hex.replace = true;
            self.hex.original = self.lighting.color;
        }
        cx.notify();
    }

    pub fn on_hex_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.hex.editing.as_mut() else {
            return;
        };
        let keystroke = &event.keystroke;
        let shortcut = keystroke.modifiers.control || keystroke.modifiers.platform;
        let mut typed = String::new();
        match keystroke.key.as_str() {
            "enter" | "tab" => {
                self.finish_hex(true, cx);
                window.blur(cx);
                return;
            }
            "escape" => {
                self.finish_hex(false, cx);
                window.blur(cx);
                return;
            }
            "backspace" => {
                if self.hex.replace {
                    text.clear();
                } else {
                    text.pop();
                }
                self.hex.replace = false;
            }
            "v" if shortcut => {
                if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    // Accept "#ff8800", "ff8800" or a color name.
                    let pasted = match pasted.trim().parse::<Rgb>() {
                        Ok(color) => hex_digits(color),
                        Err(_) => pasted,
                    };
                    text.clear();
                    typed = pasted;
                }
            }
            "c" if shortcut => {
                cx.write_to_clipboard(ClipboardItem::new_string(format!("#{text}")));
                return;
            }
            "a" if shortcut => self.hex.replace = true,
            _ if !shortcut => {
                if let Some(chars) = &keystroke.key_char {
                    typed = chars.clone();
                }
            }
            _ => {}
        }
        for ch in typed.chars().filter(char::is_ascii_hexdigit) {
            let text = self.hex.editing.as_mut().expect("checked above");
            if self.hex.replace {
                text.clear();
                self.hex.replace = false;
            }
            if text.len() < 6 {
                text.push(ch.to_ascii_lowercase());
            }
        }
        // Preview complete colors while typing.
        let text = self.hex.editing.clone().unwrap_or_default();
        if text.len() == 6
            && let Ok(color) = text.parse::<Rgb>()
            && color != self.lighting.color
        {
            self.set_color(color, true, cx);
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Leaves the hex field, applying what was typed or going back to the
    /// color before editing.
    fn finish_hex(&mut self, apply: bool, cx: &mut Context<Self>) {
        let Some(text) = self.hex.editing.take() else {
            return;
        };
        let parsed = text.parse::<Rgb>().ok().filter(|_| text.len() == 6 || text.len() == 3);
        match parsed {
            // Always commit: typing may have sent previews, which aren't saved.
            Some(color) if apply => self.set_color(color, false, cx),
            _ if self.lighting.color != self.hex.original => {
                self.set_color(self.hex.original, false, cx)
            }
            _ => cx.notify(),
        }
    }
}

pub fn hex_digits(color: Rgb) -> String {
    color.to_hex()[1..].to_owned()
}
