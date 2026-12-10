//! Interaction tests: the real view, driven by simulated input, with the
//! daemon replaced by channels.

use crate::app::Tuffglow;
use crate::ipc::{Commands, Event, Job};
use gpui::{
    Bounds, Entity, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext, point, px,
    size,
};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tuffglow_core::protocol::{AmbientStatus, Request, Status};
use tuffglow_core::{Ambient, Brightness, Effect, Lighting, Monitor, PowerStates, Rgb, Speed, State};

struct Harness<'a> {
    view: Entity<Tuffglow>,
    cx: &'a mut VisualTestContext,
    jobs: mpsc::Receiver<Job>,
    events: async_channel::Sender<Event>,
}

fn status(lighting: Lighting, power_control: bool) -> Status {
    Status {
        version: "test".into(),
        model: "ASUS TUF Gaming A15 FA506ICB".into(),
        power_control,
        state: State {
            lighting,
            brightness: Brightness::High,
            power: PowerStates::default(),
        },
        ambient: AmbientStatus::default(),
    }
}

fn monitor(name: &str, model: &str) -> Monitor {
    Monitor {
        name: name.into(),
        model: model.into(),
    }
}

/// Ambient mode on, with the helper running and reporting `monitors`.
fn ambient_status(monitors: Vec<Monitor>, follow: Option<&str>) -> Status {
    Status {
        ambient: AmbientStatus {
            settings: Ambient {
                enabled: true,
                monitor: follow.map(Into::into),
            },
            monitors,
            helper_running: true,
            color: Some(Rgb::new(0, 200, 255)),
        },
        ..status(RED_STATIC, true)
    }
}

const RED_STATIC: Lighting = Lighting {
    effect: Effect::Static,
    color: Rgb::new(0xff, 0, 0),
    speed: Speed::Medium,
};

fn start(cx: &mut TestAppContext, power_control: bool) -> Harness<'_> {
    let (sender, jobs) = mpsc::channel();
    let (events, receiver) = async_channel::unbounded();
    let (view, cx) = cx.add_window_view(|window, cx| {
        Tuffglow::new(window, cx, Commands::new(sender), receiver)
    });
    cx.simulate_resize(size(px(1000.), px(800.)));
    let harness = Harness {
        view,
        cx,
        jobs,
        events,
    };
    harness.send(Event::Status(status(RED_STATIC, power_control)));
    harness.cx.run_until_parked();
    harness
}

impl Harness<'_> {
    fn send(&self, event: Event) {
        self.events.send_blocking(event).unwrap();
    }

    fn bounds(&mut self, selector: &'static str) -> Bounds<Pixels> {
        self.cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not on screen"))
    }

    fn click(&mut self, selector: &'static str) {
        let center = self.bounds(selector).center();
        self.cx.simulate_click(center, Modifiers::none());
        self.cx.run_until_parked();
    }

    /// Requests sent to the daemon since the last call (helper jobs dropped).
    fn requests(&self) -> Vec<Request> {
        self.jobs()
            .into_iter()
            .filter_map(|job| match job {
                Job::Request(request) => Some(request),
                _ => None,
            })
            .collect()
    }

    fn jobs(&self) -> Vec<Job> {
        self.jobs.try_iter().collect()
    }

    fn show(&mut self, status: Status) {
        self.send(Event::Status(status));
        self.cx.run_until_parked();
    }

    fn lighting(&mut self) -> Lighting {
        self.view.read_with(self.cx, |view, _| view.lighting)
    }
}

/// The point at fractions (x, y) of an element's bounds.
fn at(bounds: Bounds<Pixels>, x: f32, y: f32) -> gpui::Point<Pixels> {
    point(
        bounds.origin.x + bounds.size.width * x,
        bounds.origin.y + bounds.size.height * y,
    )
}

#[gpui::test]
fn choosing_an_effect_commits_it(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    h.click("effect-color-cycle");
    assert_eq!(
        h.requests(),
        vec![Request::SetLighting {
            lighting: Lighting {
                effect: Effect::ColorCycle,
                ..RED_STATIC
            },
            preview: false,
        }]
    );
}

#[gpui::test]
fn speed_only_responds_when_the_effect_uses_it(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    h.click("speed-2");
    assert_eq!(h.requests(), vec![], "Static ignores speed");

    h.click("effect-breathing");
    h.requests();
    h.click("speed-2");
    assert_eq!(
        h.requests(),
        vec![Request::SetLighting {
            lighting: Lighting {
                effect: Effect::Breathing,
                speed: Speed::Fast,
                ..RED_STATIC
            },
            preview: false,
        }]
    );
}

#[gpui::test]
fn dragging_the_picker_previews_then_commits(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    let area = h.bounds("saturation-value");
    h.cx.simulate_mouse_down(at(area, 0.25, 0.25), MouseButton::Left, Modifiers::none());
    h.cx.simulate_mouse_move(at(area, 0.4, 0.4), MouseButton::Left, Modifiers::none());
    h.cx.simulate_mouse_move(at(area, 0.5, 0.5), MouseButton::Left, Modifiers::none());
    // Released outside the picker: the drag still ends there.
    h.cx.simulate_mouse_up(at(area, 0.5, 0.5), MouseButton::Left, Modifiers::none());
    h.cx.run_until_parked();

    let requests = h.requests();
    let (last, previews) = requests.split_last().expect("requests were sent");
    assert!(!previews.is_empty());
    for request in previews {
        assert!(matches!(request, Request::SetLighting { preview: true, .. }));
    }
    let expected = Rgb::from_hsv(0.0, 0.5, 0.5);
    let Request::SetLighting { lighting, preview } = last else {
        panic!("expected a lighting change, got {last:?}");
    };
    assert!(!preview, "the final change is committed");
    let close = |a: u8, b: u8| a.abs_diff(b) <= 3;
    assert!(
        close(lighting.color.r, expected.r)
            && close(lighting.color.g, expected.g)
            && close(lighting.color.b, expected.b),
        "{} is not close to {}",
        lighting.color,
        expected
    );

    // Moving afterwards changes nothing.
    h.cx.simulate_mouse_move(at(area, 0.9, 0.9), None, Modifiers::none());
    h.cx.run_until_parked();
    assert_eq!(h.requests(), vec![]);
}

#[gpui::test]
fn dragging_past_the_hue_bar_clamps(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    let bar = h.bounds("hue");
    h.cx.simulate_mouse_down(at(bar, 0.5, 0.5), MouseButton::Left, Modifiers::none());
    h.cx.simulate_mouse_move(
        point(bar.origin.x + bar.size.width + px(200.), bar.center().y),
        MouseButton::Left,
        Modifiers::none(),
    );
    h.cx.simulate_mouse_up(
        point(bar.origin.x + bar.size.width + px(200.), bar.center().y),
        MouseButton::Left,
        Modifiers::none(),
    );
    h.cx.run_until_parked();
    let (hue, _, _) = h.view.read_with(h.cx, |view, _| view.hsv);
    assert!(hue > 359.0 && hue < 360.0, "hue {hue}");
    // Red at the right end, not wrapped around.
    let color = h.lighting().color;
    assert_eq!(color.r, 255);
}

#[gpui::test]
fn typing_a_hex_color(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    h.click("hex");
    h.cx.simulate_keystrokes("0 0 f f 8 8");
    h.cx.run_until_parked();
    let green = Rgb::new(0, 0xff, 0x88);
    assert_eq!(
        h.requests(),
        vec![Request::SetLighting {
            lighting: Lighting { color: green, ..RED_STATIC },
            preview: true,
        }]
    );
    h.cx.simulate_keystrokes("enter");
    h.cx.run_until_parked();
    assert_eq!(
        h.requests(),
        vec![Request::SetLighting {
            lighting: Lighting { color: green, ..RED_STATIC },
            preview: false,
        }]
    );
}

#[gpui::test]
fn escape_restores_the_color(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    h.click("hex");
    h.cx.simulate_keystrokes("1 2 3 4 5 6 escape");
    h.cx.run_until_parked();
    let requests = h.requests();
    assert_eq!(
        requests.last(),
        Some(&Request::SetLighting {
            lighting: RED_STATIC,
            preview: false,
        })
    );
    assert_eq!(h.lighting(), RED_STATIC);
}

#[gpui::test]
fn swatches_set_the_color(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    h.click("swatch-cyan");
    assert_eq!(
        h.requests(),
        vec![Request::SetLighting {
            lighting: Lighting {
                color: "cyan".parse().unwrap(),
                ..RED_STATIC
            },
            preview: false,
        }]
    );
}

#[gpui::test]
fn stale_echoes_do_not_undo_a_change(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    h.click("effect-strobe");
    // The daemon's notification about an earlier state arrives late.
    h.send(Event::Status(status(RED_STATIC, true)));
    h.cx.run_until_parked();
    assert_eq!(h.lighting().effect, Effect::Strobe);
}

#[gpui::test]
fn changes_from_elsewhere_show_up(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    let blue_breathing = Lighting {
        effect: Effect::Breathing,
        color: Rgb::new(0, 0x44, 0xff),
        speed: Speed::Slow,
    };
    h.send(Event::Status(status(blue_breathing, true)));
    h.cx.run_until_parked();
    assert_eq!(h.lighting(), blue_breathing);
}

#[gpui::test]
fn brightness_buttons(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    h.click("brightness-0");
    assert_eq!(
        h.requests(),
        vec![Request::SetBrightness {
            brightness: Brightness::Off
        }]
    );
}

#[gpui::test]
fn power_switches(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    h.click("power-2");
    assert_eq!(
        h.requests(),
        vec![Request::SetPower {
            power: PowerStates {
                sleep: true,
                ..PowerStates::default()
            }
        }]
    );
}

#[gpui::test]
fn power_switches_need_root(cx: &mut TestAppContext) {
    let mut h = start(cx, false);
    h.click("power-2");
    assert_eq!(h.requests(), vec![]);
}

#[gpui::test]
fn errors_roll_back_to_the_daemon_state(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    h.click("effect-strobe");
    h.send(Event::Error("writing kbd_rgb_mode: Permission denied".into()));
    h.cx.run_until_parked();
    assert_eq!(h.lighting(), RED_STATIC);
    let toast = h.view.read_with(h.cx, |view, _| view.toast.clone());
    assert_eq!(toast.as_deref(), Some("writing kbd_rgb_mode: Permission denied"));
}

#[gpui::test]
fn offline_hides_the_controls(cx: &mut TestAppContext) {
    let h = start(cx, true);
    h.send(Event::Disconnected(crate::ipc::NOT_RUNNING.into()));
    h.cx.run_until_parked();
    assert!(h.cx.debug_bounds("saturation-value").is_none());
    h.send(Event::Status(status(RED_STATIC, true)));
    h.cx.run_until_parked();
    assert!(h.cx.debug_bounds("saturation-value").is_some());
}

#[gpui::test]
fn ambient_tile_turns_on_ambient_and_starts_the_helper(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    h.click("effect-ambient");
    assert_eq!(
        h.jobs(),
        vec![
            Job::Request(Request::SetAmbient {
                enabled: true,
                monitor: None
            }),
            Job::StartHelper,
        ],
        "the setting goes first, so the service's check passes"
    );
}

#[gpui::test]
fn monitor_picker_only_with_several_monitors(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    h.show(ambient_status(vec![monitor("eDP-1", "0x1521")], None));
    assert!(h.cx.debug_bounds("monitor-0").is_none(), "one monitor: no picker");

    h.show(ambient_status(
        vec![monitor("eDP-1", "0x1521"), monitor("HDMI-A-1", "LG ULTRAGEAR")],
        None,
    ));
    assert!(h.cx.debug_bounds("monitor-0").is_some());
    h.click("monitor-1");
    assert_eq!(
        h.requests(),
        vec![Request::SetAmbient {
            enabled: true,
            monitor: Some("HDMI-A-1".into())
        }]
    );

    // Unplugged again: the picker goes away.
    h.show(ambient_status(vec![monitor("eDP-1", "0x1521")], Some("HDMI-A-1")));
    assert!(h.cx.debug_bounds("monitor-0").is_none());
}

#[gpui::test]
fn choosing_an_effect_leaves_ambient_mode(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    h.show(ambient_status(vec![monitor("eDP-1", "")], None));
    // Static is the saved effect; choosing it still ends ambient mode.
    h.click("effect-static");
    assert_eq!(
        h.jobs(),
        vec![
            Job::Request(Request::SetLighting {
                lighting: RED_STATIC,
                preview: false
            }),
            Job::StopHelper,
        ]
    );
    assert!(!h.view.read_with(h.cx, |view, _| view.ambient.enabled));
}

#[gpui::test]
fn color_and_speed_are_locked_in_ambient_mode(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    h.show(ambient_status(vec![monitor("eDP-1", "")], None));
    h.click("swatch-cyan");
    h.click("hex");
    h.cx.simulate_keystrokes("0 0 f f 0 0 enter");
    h.cx.run_until_parked();
    assert_eq!(h.requests(), vec![]);
    assert!(h.cx.debug_bounds("speed-0").is_none(), "speed is replaced by ambient options");
}

#[gpui::test]
fn a_missing_helper_can_be_restarted(cx: &mut TestAppContext) {
    let mut h = start(cx, true);
    let mut status = ambient_status(vec![], None);
    status.ambient.helper_running = false;
    h.show(status);
    // Past the time the helper gets to start.
    h.view.update(h.cx, |view, cx| {
        view.ambient_since = Some(Instant::now() - Duration::from_secs(10));
        cx.notify();
    });
    h.cx.run_until_parked();
    h.click("start-helper");
    assert_eq!(h.jobs(), vec![Job::StartHelper]);
}
