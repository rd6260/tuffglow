//! Rendering of the main window.

use crate::app::{Connection, Drag, Tuffglow, hex_digits};
use crate::keyboard;
use crate::theme::{Theme, ThemeMode};
use crate::widgets::{Segmented, card, header, icon, switch};
use gpui::{
    AnimationExt, AnyElement, BoxShadow, Context, DispatchPhase, MouseMoveEvent, MouseUpEvent, Div, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Bounds, Render, SharedString, Styled, Window, canvas,
    div, hsla, linear_color_stop, linear_gradient, prelude::*, px, relative,
};
use std::cell::Cell;
use std::rc::Rc;
use tuffglow_core::{Brightness, Effect, Lighting, PowerStates, Speed, color};

/// Key pitch of the keyboard drawing, in pixels.
const KEY_UNIT: f32 = 23.0;
const LEFT_COLUMN: f32 = 540.0;
const MAX_CONTENT_WIDTH: f32 = 1120.0;

impl Render for Tuffglow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme(window);
        let connected = matches!(self.connection, Connection::Connected);
        let animating = connected
            && !cx.reduce_motion()
            && !self.ambient.enabled
            && self.lighting.effect != Effect::Static
            && self.brightness != Brightness::Off;
        if animating {
            window.request_animation_frame();
        }

        let body = match &self.connection {
            Connection::Connected => self.render_controls(&theme, window, cx).into_any_element(),
            Connection::Connecting => render_connecting(&theme).into_any_element(),
            Connection::Offline(reason) => render_offline(&theme, reason.clone()).into_any_element(),
        };

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.bg)
            .text_color(theme.text)
            .font_family("Inter")
            .text_sm()
            .when(self.drag.is_some(), |this| this.child(drag_tracker(cx)))
            .child(self.render_header(&theme, cx))
            .child(body)
            .children(self.render_toast(&theme, cx))
    }
}

impl Tuffglow {
    /// The color and intensity the keyboard shows right now.
    fn current_frame(&self, cx: &Context<Self>) -> (Hsla, f32) {
        if self.ambient.enabled {
            let factor = keyboard::brightness_factor(self.brightness);
            return match self.status.as_ref().and_then(|status| status.ambient.color) {
                Some(color) => (keyboard::to_hsla(color), factor),
                // Waiting for the helper's first color.
                None => (hsla(0., 0., 0.85, 1.), 0.25 * factor),
            };
        }
        let t = if cx.reduce_motion() {
            0.0
        } else {
            self.started.elapsed().as_secs_f32()
        };
        let (color, intensity) = if cx.reduce_motion() {
            (keyboard::to_hsla(self.lighting.color), 1.0)
        } else {
            keyboard::frame(&self.lighting, t)
        };
        (color, intensity * keyboard::brightness_factor(self.brightness))
    }

    fn render_header(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let model: SharedString = match &self.status {
            Some(status) => status.model.clone().into(),
            None => "ASUS TUF keyboard lighting".into(),
        };
        let connected = matches!(self.connection, Connection::Connected);
        let (dot, label) = match self.connection {
            Connection::Connected => (theme.success, "Connected"),
            Connection::Connecting => (theme.text_faint, "Connecting"),
            Connection::Offline(_) => (theme.danger, "Daemon offline"),
        };

        let logo_color = if connected {
            Some(self.current_frame(cx).0)
        } else {
            None
        };

        div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .h(px(72.))
            .px(px(28.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(logo(theme, logo_color))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("TuffGlow"),
                            )
                            .child(div().text_xs().text_color(theme.text_muted).child(model)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(
                                div()
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(dot)
                                    .shadow(vec![
                                        BoxShadow::new(px(0.), px(0.), dot.opacity(0.6))
                                            .blur_radius(px(6.)),
                                    ]),
                            )
                            .child(label),
                    )
                    .child(self.render_theme_switcher(theme, cx)),
            )
    }

    fn render_theme_switcher(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.preferences.theme;
        div()
            .flex()
            .p(px(3.))
            .gap(px(2.))
            .rounded_lg()
            .bg(theme.inset)
            .border_1()
            .border_color(theme.border)
            .children(ThemeMode::ALL.into_iter().map(|mode| {
                let selected = mode == current;
                div()
                    .id(("theme", mode as usize))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(30.))
                    .h(px(24.))
                    .rounded_md()
                    .text_color(if selected { theme.text } else { theme.text_faint })
                    .when(selected, |this| {
                        this.bg(theme.raised).shadow(vec![
                            BoxShadow::new(px(0.), px(1.), theme.shadow).blur_radius(px(2.)),
                        ])
                    })
                    .when(!selected, |this| {
                        this.cursor_pointer()
                            .hover(|style| style.text_color(theme.text_muted))
                    })
                    .tooltip(Tooltip::view(theme, mode.label()))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_theme(mode, cx)))
                    .child(icon(mode.icon(), 14.).text_color(if selected {
                        theme.text
                    } else {
                        theme.text_faint
                    }))
            }))
    }

    fn render_controls(
        &self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div().id("scroll").flex_1().overflow_y_scroll().flex().justify_center().child(
            div()
                .flex()
                .items_start()
                .gap_5()
                .w_full()
                .max_w(px(MAX_CONTENT_WIDTH))
                .px(px(28.))
                .pb(px(28.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_5()
                        .w(px(LEFT_COLUMN))
                        .flex_none()
                        .child(self.render_preview(theme, cx))
                        .child(self.render_brightness(theme, cx))
                        .child(self.render_power(theme, cx)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_5()
                        .flex_1()
                        .min_w(px(380.))
                        .child(self.render_effects(theme, cx))
                        .child(self.render_color(theme, window, cx)),
                ),
        )
    }

    fn render_preview(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let (color, intensity) = self.current_frame(cx);
        let lighting = &self.lighting;
        let mut summary = lighting.effect.label().to_owned();
        if lighting.effect.uses_color() {
            summary.push_str(&format!(" · {}", lighting.color.to_hex().to_uppercase()));
        }
        if lighting.effect.uses_speed() {
            summary.push_str(&format!(" · {}", lighting.speed.label()));
        }
        if self.ambient.enabled {
            let ambient = self.status.as_ref().map(|status| &status.ambient);
            summary = match ambient.and_then(|a| a.color.filter(|_| a.helper_running)) {
                Some(color) => format!("Ambient · {}", color.to_hex().to_uppercase()),
                None => "Ambient · waiting for the helper".to_owned(),
            };
        }
        if self.brightness == Brightness::Off {
            summary = "Lights off".to_owned();
        }

        card(theme)
            .child(header(theme, "Preview", Some(summary.into())))
            .child(
                div()
                    .flex()
                    .justify_center()
                    .py(px(30.))
                    .rounded_xl()
                    .bg(hsla(240. / 360., 0.08, 0.035, 1.0))
                    .border_1()
                    .border_color(if theme.dark {
                        theme.border
                    } else {
                        hsla(240. / 360., 0.06, 0.12, 1.0)
                    })
                    .child(keyboard::render(color, intensity, KEY_UNIT)),
            )
    }

    fn render_brightness(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        card(theme)
            .child(header(theme, "Brightness", None))
            .child(
                Segmented::new(
                    "brightness",
                    Brightness::ALL.iter().map(|b| b.label().into()).collect(),
                    self.brightness.level() as usize,
                )
                .on_select(cx.listener(|this, index: &usize, _, cx| {
                    this.set_brightness(Brightness::ALL[*index], cx)
                }))
                .render(theme),
            )
    }

    fn render_power(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let enabled = self.power_control();
        let note = (!enabled).then(|| SharedString::from("Needs tuffglowd running as root"));
        type Field = fn(&mut PowerStates) -> &mut bool;
        let rows: [(&str, &str, Field); 4] = [
            ("Boot", "While starting up", |p| &mut p.boot),
            ("Awake", "While in use", |p| &mut p.awake),
            ("Sleep", "While suspended", |p| &mut p.sleep),
            ("Shutdown", "While powered off", |p| &mut p.shutdown),
        ];
        let power = self.power;
        card(theme)
            .child(header(theme, "Lit when", note))
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap_3()
                    .children(rows.into_iter().enumerate().map(|(index, (title, detail, field))| {
                        let mut current = power;
                        let on = *field(&mut current);
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_4()
                            .py_3()
                            .rounded_xl()
                            .bg(theme.inset)
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(div().font_weight(FontWeight::MEDIUM).child(title))
                                    .child(div().text_xs().text_color(theme.text_muted).child(detail)),
                            )
                            .child(switch(
                                theme,
                                ("power", index),
                                on,
                                enabled,
                                cx.listener(move |this, on: &bool, _, cx| {
                                    let mut power = this.power;
                                    *field(&mut power) = *on;
                                    this.set_power(power, cx);
                                }),
                            ))
                    })),
            )
    }

    fn render_effects(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let (frame_color, intensity) = self.current_frame(cx);
        let ambient = self.ambient.enabled;
        let tiles = Effect::ALL.into_iter().map(|effect| {
            let selected = !ambient && effect == self.lighting.effect;
            let swatch = if selected {
                live_swatch(frame_color, intensity).into_any_element()
            } else {
                effect_icon(effect, &self.lighting).into_any_element()
            };
            effect_tile(theme, format!("effect-{effect}"), selected, swatch)
                .id(("effect", effect.mode_id() as usize))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.ambient.enabled || this.lighting.effect != effect {
                        this.set_effect(effect, cx);
                    }
                }))
                .child(tile_text(theme, selected, effect.label(), effect.description()))
        });

        let following = self
            .status
            .as_ref()
            .filter(|status| ambient && status.ambient.helper_running)
            .and_then(|status| self.ambient.resolve(&status.ambient.monitors))
            .map(|monitor| {
                if self.brightness == Brightness::Off {
                    "Paused, lights off".to_owned()
                } else {
                    format!("Following {}", monitor.label())
                }
            });
        let ambient_swatch = if ambient {
            live_swatch(frame_color, intensity).into_any_element()
        } else {
            ambient_icon().into_any_element()
        };
        let ambient_tile = effect_tile(theme, "effect-ambient".to_owned(), ambient, ambient_swatch)
            .id("effect-ambient")
            .col_span_full()
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.ambient.enabled {
                    this.start_ambient(cx);
                }
            }))
            .child(div().flex_1().child(tile_text(theme, ambient, "Ambient", "Follows your screen")))
            .children(following.map(|text| {
                div().flex_none().text_xs().text_color(theme.text_faint).child(text)
            }));

        card(theme)
            .child(header(theme, "Effect", None))
            .child(div().grid().grid_cols(2).gap_3().children(tiles).child(ambient_tile))
            .child(if ambient {
                self.render_ambient_options(theme, cx).into_any_element()
            } else {
                self.render_speed(theme, cx).into_any_element()
            })
    }

    /// The monitor to follow, when there is a choice, and whether the helper runs.
    fn render_ambient_options(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let monitors = self.monitors();
        let helper_running = self
            .status
            .as_ref()
            .is_some_and(|status| status.ambient.helper_running);
        let starting = self
            .ambient_since
            .is_some_and(|since| since.elapsed() < crate::app::HELPER_GRACE);

        let helper = (!helper_running).then(|| {
            if starting {
                div()
                    .text_xs()
                    .text_color(theme.text_faint)
                    .child("Starting the ambient helper…")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .bg(theme.inset)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(div().size(px(7.)).flex_none().rounded_full().bg(theme.danger))
                            .child("The ambient helper isn't running"),
                    )
                    .child(
                        div()
                            .id("start-helper")
                            .debug_selector(|| "start-helper".into())
                            .flex_none()
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .bg(theme.strong)
                            .text_color(theme.on_strong)
                            .cursor_pointer()
                            .hover(|style| style.opacity(0.85))
                            .on_click(cx.listener(|this, _, _, cx| this.restart_helper(cx)))
                            .child("Start helper"),
                    )
                    .into_any_element()
            }
        });

        // Only offered when there's more than one monitor to choose from.
        let picker = (monitors.len() > 1).then(|| {
            let selected = self
                .ambient
                .resolve(monitors)
                .and_then(|current| monitors.iter().position(|m| m.name == current.name))
                .unwrap_or(0);
            let names: Vec<String> = monitors.iter().map(|m| m.name.clone()).collect();
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(subheader(theme, "Screen", None))
                .child(
                    Segmented::new(
                        "monitor",
                        monitors.iter().map(|m| m.label().into()).collect(),
                        selected,
                    )
                    .on_select(cx.listener(move |this, index: &usize, _, cx| {
                        this.follow_monitor(names[*index].clone(), cx)
                    }))
                    .render(theme),
                )
        });

        div()
            .flex()
            .flex_col()
            .gap_3()
            .pt_1()
            .children(picker)
            .children(helper)
    }

    fn render_color(&self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let enabled = self.color_enabled();
        let note = if self.ambient.enabled {
            Some(SharedString::from("Controlled by Ambient"))
        } else {
            (!enabled).then(|| {
                SharedString::from(format!("Not used by {}", self.lighting.effect.label()))
            })
        };
        let (h, s, v) = self.hsv;
        let hue_color = hsla(h / 360.0, 1.0, 0.5, 1.0);
        let color = keyboard::to_hsla(self.lighting.color);
        let white = hsla(0., 0., 1., 1.);
        let black = hsla(0., 0., 0., 1.);
        let dragging = self.drag.is_some();

        let saturation_value = div()
            .id("saturation-value")
            .debug_selector(|| "saturation-value".into())
            .relative()
            .h(px(112.))
            .w_full()
            .rounded_xl()
            .bg(hue_color)
            .when(enabled, |this| this.cursor_crosshair())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, _, cx| this.start_drag(Drag::SaturationValue, event, cx)),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_xl()
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(white, 0.),
                        linear_color_stop(white.opacity(0.), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_xl()
                    .border_1()
                    .border_color(hsla(0., 0., 0., 0.08))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(black.opacity(0.), 0.),
                        linear_color_stop(black, 1.),
                    )),
            )
            .child(bounds_tracker(self.sv_bounds.clone()))
            .child(
                knob(color, 18.)
                    .left(relative(s))
                    .top(relative(1.0 - v)),
            );

        let stops = 6;
        let hue_bar = div()
            .id("hue")
            .debug_selector(|| "hue".into())
            .relative()
            .h(px(14.))
            .w_full()
            .flex()
            .when(enabled, |this| this.cursor_pointer())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, _, cx| this.start_drag(Drag::Hue, event, cx)),
            )
            .children((0..stops).map(|i| {
                let from = hsla(i as f32 / stops as f32, 1., 0.5, 1.);
                let to = hsla((i + 1) as f32 / stops as f32 % 1.0, 1., 0.5, 1.);
                div()
                    .flex_1()
                    .h_full()
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(from, 0.),
                        linear_color_stop(to, 1.),
                    ))
                    .when(i == 0, |this| this.rounded_l_full())
                    .when(i == stops - 1, |this| this.rounded_r_full())
            }))
            .child(bounds_tracker(self.hue_bounds.clone()))
            .child(knob(hue_color, 20.).left(relative(h / 360.0)).top(relative(0.5)));

        let swatches = div().flex().flex_wrap().gap(px(7.)).flex_1().children(
            color::NAMED.iter().enumerate().map(|(index, (name, swatch))| {
                let swatch = *swatch;
                let selected = swatch == self.lighting.color;
                let fill = keyboard::to_hsla(swatch);
                div()
                    .id(("swatch", index))
                    .debug_selector(|| format!("swatch-{name}"))
                    .size(px(22.))
                    .rounded_full()
                    .bg(fill)
                    .border_2()
                    .border_color(if selected { theme.surface } else { hsla(0., 0., 0., 0.06) })
                    .when(selected, |this| {
                        this.shadow(vec![
                            BoxShadow::new(px(0.), px(0.), theme.strong).spread_radius(px(2.)),
                        ])
                    })
                    .when(enabled && !selected, |this| {
                        this.cursor_pointer().hover(|style| {
                            style.shadow(vec![
                                BoxShadow::new(px(0.), px(0.), theme.border_strong)
                                    .spread_radius(px(2.)),
                            ])
                        })
                    })
                    .tooltip(Tooltip::view(theme, capitalize(name)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.color_enabled() {
                            this.set_color(swatch, false, cx);
                        }
                    }))
            }),
        );

        card(theme)
            .child(header(theme, "Color", note))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .when(!enabled, |this| this.opacity(0.35))
                    .child(saturation_value)
                    .child(div().px(px(2.)).child(hue_bar))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_4()
                            .child(self.render_hex_field(theme, window, cx))
                            .child(swatches),
                    ),
            )
            .when(dragging, |this| this.cursor_crosshair())
    }

    fn render_hex_field(&self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.hex.focus.is_focused(window);
        let editing = self.hex.editing.as_ref().filter(|_| focused);
        let text = match editing {
            Some(text) => text.to_uppercase(),
            None => hex_digits(self.lighting.color).to_uppercase(),
        };
        let selected = editing.is_some() && self.hex.replace;

        let caret = div()
            .w(px(1.5))
            .h(px(15.))
            .bg(theme.text)
            .with_animation(
                "caret",
                gpui::Animation::new(std::time::Duration::from_millis(1000)).repeat(),
                |this, t| this.opacity(if t < 0.55 { 1.0 } else { 0.0 }),
            );

        div()
            .id("hex")
            .debug_selector(|| "hex".into())
            .track_focus(&self.hex.focus)
            .on_key_down(cx.listener(Self::on_hex_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.focus_hex(window, cx)),
            )
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .w(px(128.))
            .h(px(36.))
            .px_3()
            .rounded_lg()
            .bg(theme.inset)
            .border_1()
            .border_color(if focused { theme.strong.opacity(0.7) } else { theme.border })
            .when(focused, |this| {
                this.shadow(vec![
                    BoxShadow::new(px(0.), px(0.), theme.strong.opacity(0.12)).spread_radius(px(3.)),
                ])
            })
            .cursor_text()
            .child(
                div()
                    .size(px(14.))
                    .rounded_full()
                    .flex_none()
                    .bg(keyboard::to_hsla(self.lighting.color))
                    .border_1()
                    .border_color(hsla(0., 0., 0., 0.1)),
            )
            .child(div().text_color(theme.text_faint).child("#"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .font_weight(FontWeight::MEDIUM)
                    .child(
                        div()
                            .when(selected, |this| this.bg(theme.strong.opacity(0.15)).rounded_sm())
                            .child(text),
                    )
                    .when(editing.is_some() && !selected, |this| this.child(caret)),
            )
    }

    fn render_speed(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let enabled = self.speed_enabled();
        let note = (!enabled).then(|| {
            SharedString::from(format!("Not used by {}", self.lighting.effect.label()))
        });
        let selected = Speed::ALL
            .iter()
            .position(|s| *s == self.lighting.speed)
            .unwrap_or(1);
        div().flex().flex_col().gap_3().pt_1().child(subheader(theme, "Speed", note)).child(
            Segmented::new(
                "speed",
                Speed::ALL.iter().map(|s| s.label().into()).collect(),
                selected,
            )
            .enabled(enabled)
            .on_select(cx.listener(|this, index: &usize, _, cx| {
                this.set_speed(Speed::ALL[*index], cx)
            }))
            .render(theme),
        )
    }

    fn render_toast(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let message = self.toast.clone()?;
        Some(
            div()
                .absolute()
                .bottom(px(24.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("toast")
                        .flex()
                        .items_center()
                        .gap_3()
                        .max_w(px(620.))
                        .px_4()
                        .py(px(10.))
                        .rounded_xl()
                        .bg(theme.strong)
                        .text_color(theme.on_strong)
                        .cursor_pointer()
                        .shadow(vec![
                            BoxShadow::new(px(0.), px(10.), hsla(0., 0., 0., 0.25)).blur_radius(px(30.)),
                        ])
                        .on_click(cx.listener(|this, _, _, cx| this.dismiss_toast(cx)))
                        .child(div().size(px(8.)).flex_none().rounded_full().bg(theme.danger))
                        .child(message),
                ),
        )
    }
}

/// Sends every pointer move and release in the window to the view, wherever
/// the pointer is.
fn drag_tracker(cx: &mut Context<Tuffglow>) -> impl IntoElement {
    let view = cx.entity();
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let moved = view.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    moved.update(cx, |this, cx| this.on_mouse_move(event, cx));
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    view.update(cx, |this, cx| this.on_mouse_up(event, cx));
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// Records an element's bounds during layout, for turning pointer
/// positions into picker values.
fn bounds_tracker(cell: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {})
        .absolute()
        .inset_0()
}

/// A round handle centered on its `left`/`top` position.
fn knob(fill: Hsla, size: f32) -> Div {
    div()
        .absolute()
        .size(px(size))
        .ml(px(-size / 2.0))
        .mt(px(-size / 2.0))
        .rounded_full()
        .bg(fill)
        .border(px(3.))
        .border_color(hsla(0., 0., 1., 1.))
        .shadow(vec![
            BoxShadow::new(px(0.), px(1.), hsla(0., 0., 0., 0.3)).blur_radius(px(4.)),
            BoxShadow::new(px(0.), px(0.), hsla(0., 0., 0., 0.12)).spread_radius(px(1.)),
        ])
}

fn logo(theme: &Theme, color: Option<Hsla>) -> impl IntoElement {
    let base = div().size(px(34.)).rounded(px(10.)).flex_none();
    match color {
        Some(color) => base
            .bg(linear_gradient(
                145.,
                linear_color_stop(color.blend(hsla(0., 0., 1., 0.25)), 0.),
                linear_color_stop(color.blend(hsla(0., 0., 0., 0.35)), 1.),
            ))
            .shadow(vec![
                BoxShadow::new(px(0.), px(4.), color.opacity(0.45)).blur_radius(px(14.)),
            ])
            .border_1()
            .border_color(hsla(0., 0., 1., 0.2)),
        None => base.bg(theme.inset).border_1().border_color(theme.border),
    }
}

/// A selectable effect tile; the caller adds its id, click handler and text.
fn effect_tile(theme: &Theme, selector: String, selected: bool, swatch: AnyElement) -> Div {
    div()
        .debug_selector(|| selector)
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .py(px(9.))
        .rounded_xl()
        .border_1()
        .when(selected, |this| this.bg(theme.inset).border_color(theme.strong.opacity(0.85)))
        .when(!selected, |this| {
            this.border_color(theme.border)
                .cursor_pointer()
                .hover(|style| style.bg(theme.hover).border_color(theme.border_strong))
        })
        .child(swatch)
}

fn tile_text(theme: &Theme, selected: bool, title: &'static str, detail: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .child(
            div()
                .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                .child(title),
        )
        .child(div().text_xs().text_color(theme.text_muted).truncate().child(detail))
}

/// A still picture of ambient mode: the colors of a screen.
fn ambient_icon() -> impl IntoElement {
    swatch_frame().child(
        div().absolute().inset(px(6.)).rounded_md().bg(linear_gradient(
            135.,
            linear_color_stop(hsla(0.55, 0.9, 0.55, 1.), 0.),
            linear_color_stop(hsla(0.85, 0.85, 0.6, 1.), 1.),
        )),
    )
}

/// The selected effect's swatch, animated in step with the keyboard.
fn live_swatch(color: Hsla, intensity: f32) -> impl IntoElement {
    swatch_frame().child(
        div()
            .absolute()
            .inset(px(6.))
            .rounded_md()
            .bg(color.opacity(0.08 + 0.92 * intensity))
            .shadow(vec![
                BoxShadow::new(px(0.), px(0.), color.opacity(0.7 * intensity)).blur_radius(px(8.)),
            ]),
    )
}

/// A still picture of an effect for the unselected tiles.
fn effect_icon(effect: Effect, lighting: &Lighting) -> impl IntoElement {
    let color = keyboard::to_hsla(lighting.color);
    let inner = || div().absolute().inset(px(6.)).rounded_md();
    let fill = match effect {
        Effect::Static => inner().bg(color),
        Effect::Breathing => inner().bg(linear_gradient(
            180.,
            linear_color_stop(color, 0.),
            linear_color_stop(color.opacity(0.08), 1.),
        )),
        Effect::ColorCycle => inner().flex().children((0..3).map(|i| {
            div().flex_1().h_full().bg(linear_gradient(
                90.,
                linear_color_stop(hsla(i as f32 / 3.0, 1., 0.5, 1.), 0.),
                linear_color_stop(hsla((i + 1) as f32 / 3.0 % 1.0, 1., 0.5, 1.), 1.),
            ))
            .when(i == 0, |this| this.rounded_l_md())
            .when(i == 2, |this| this.rounded_r_md())
        })),
        Effect::Strobe => inner().flex().gap(px(3.)).children((0..3).map(|i| {
            div()
                .flex_1()
                .h_full()
                .rounded_sm()
                .bg(if i % 2 == 0 { color } else { color.opacity(0.12) })
        })),
    };
    swatch_frame().child(fill)
}

fn swatch_frame() -> Div {
    div()
        .relative()
        .flex_none()
        .size(px(34.))
        .rounded_lg()
        .bg(hsla(240. / 360., 0.08, 0.06, 1.))
        .border_1()
        .border_color(hsla(0., 0., 1., 0.06))
}

fn render_connecting(theme: &Theme) -> impl IntoElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme.text_muted)
        .child("Connecting to tuffglowd…")
}

fn render_offline(theme: &Theme, reason: SharedString) -> impl IntoElement {
    let command = |text: &'static str| {
        div()
            .w_full()
            .px_4()
            .py_3()
            .rounded_lg()
            .bg(theme.inset)
            .border_1()
            .border_color(theme.border)
            .font_weight(FontWeight::MEDIUM)
            .child(text)
    };
    div().flex_1().flex().items_center().justify_center().p_8().child(
        card(theme)
            .w(px(480.))
            .gap_5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Can't reach the lighting daemon"),
                    )
                    .child(div().text_color(theme.text_muted).child(
                        "TuffGlow changes the keyboard through tuffglowd, a small background service that talks to the hardware.",
                    ))
                    .when(reason.as_ref() != crate::ipc::NOT_RUNNING, |this| {
                        this.child(div().text_xs().text_color(theme.danger).child(reason))
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_xs().text_color(theme.text_faint).child("Start it with"))
                    .child(command("sudo systemctl enable --now tuffglowd")),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_faint)
                    .child("This window reconnects on its own once the daemon is up."),
            ),
    )
}

fn subheader(theme: &Theme, title: &'static str, note: Option<SharedString>) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .text_xs()
        .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.text_muted).child(title))
        .children(note.map(|note| div().text_color(theme.text_faint).child(note)))
}

fn capitalize(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A plain text tooltip.
pub struct Tooltip {
    text: SharedString,
    theme: Theme,
}

impl Tooltip {
    fn view(theme: &Theme, text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
        let theme = *theme;
        let text = text.into();
        move |_, cx| {
            cx.new(|_| Tooltip {
                text: text.clone(),
                theme,
            })
            .into()
        }
    }
}

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        div()
            .font_family("Inter")
            .text_xs()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(theme.strong)
            .text_color(theme.on_strong)
            .shadow(vec![
                BoxShadow::new(px(0.), px(4.), hsla(0., 0., 0., 0.2)).blur_radius(px(12.)),
            ])
            .child(self.text.clone())
    }
}
