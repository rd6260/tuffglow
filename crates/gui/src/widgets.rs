//! Small building blocks shared by the sections of the window.

use crate::theme::Theme;
use gpui::{
    AnimationExt, App, BoxShadow, ClickEvent, Div, ElementId, FontWeight,
    ParentElement, SharedString, SpringAnimation, SpringConfig, Stateful, Styled, Window, div,
    prelude::*, px, relative, svg,
};

pub fn spring() -> SpringConfig {
    SpringConfig::new(420.0, 34.0, 1.0)
}

pub fn card(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_4()
        .p_5()
        .rounded_2xl()
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border)
        .shadow(vec![
            BoxShadow::new(px(0.), px(1.), theme.shadow).blur_radius(px(2.)),
            BoxShadow::new(px(0.), px(8.), theme.shadow.opacity(0.5)).blur_radius(px(24.)),
        ])
}

/// A section title with an optional muted note on the right.
pub fn header(
    theme: &Theme,
    title: impl Into<SharedString>,
    note: Option<SharedString>,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .child(title.into()),
        )
        .children(note.map(|note| div().text_xs().text_color(theme.text_faint).child(note)))
}

pub fn icon(path: &'static str, size: f32) -> gpui::Svg {
    svg().path(path).size(px(size)).flex_none()
}

type ClickHandler = Box<dyn Fn(&usize, &mut Window, &mut App)>;

/// A row of equally sized options with a sliding thumb behind the selected one.
pub struct Segmented {
    id: &'static str,
    options: Vec<SharedString>,
    selected: usize,
    enabled: bool,
    on_select: Option<ClickHandler>,
}

impl Segmented {
    pub fn new(id: &'static str, options: Vec<SharedString>, selected: usize) -> Self {
        Segmented {
            id,
            options,
            selected,
            enabled: true,
            on_select: None,
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Box::new(handler));
        self
    }

    pub fn render(self, theme: &Theme) -> Stateful<Div> {
        let count = self.options.len().max(1) as f32;
        let fraction = self.selected as f32 / count;
        let handler = std::rc::Rc::new(self.on_select);
        let enabled = self.enabled;

        let thumb = div()
            .absolute()
            .top(px(3.))
            .bottom(px(3.))
            .w(relative(1.0 / count))
            .px(px(3.))
            .child(
                div()
                    .size_full()
                    .rounded_lg()
                    .bg(theme.raised)
                    .border_1()
                    .border_color(if theme.dark { theme.border_strong } else { theme.border })
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(1.), theme.shadow).blur_radius(px(3.)),
                    ]),
            )
            .with_spring(
                ElementId::NamedChild(std::sync::Arc::new(self.id.into()), "thumb".into()),
                SpringAnimation::new(spring()).to(fraction),
                |this, left| this.left(relative(left)),
            );

        let name = self.id;
        let segments = self.options.into_iter().enumerate().map(|(index, label)| {
            let selected = index == self.selected;
            let handler = handler.clone();
            div()
                .id(index)
                .debug_selector(|| format!("{name}-{index}"))
                .relative()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .h_full()
                .text_sm()
                .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                .text_color(if selected { theme.text } else { theme.text_muted })
                .when(enabled && !selected, |this| {
                    this.cursor_pointer()
                        .hover(|style| style.text_color(theme.text))
                })
                .when(enabled, |this| {
                    this.on_click(move |_: &ClickEvent, window, cx| {
                        if let Some(handler) = handler.as_ref() {
                            handler(&index, window, cx);
                        }
                    })
                })
                .child(label)
        });

        div()
            .id(self.id)
            .relative()
            .flex()
            .h(px(38.))
            .w_full()
            .rounded_xl()
            .bg(theme.inset)
            .border_1()
            .border_color(theme.border)
            .when(!enabled, |this| this.opacity(0.45))
            .child(thumb)
            .children(segments)
    }
}

/// A switch, sliding its knob between off and on.
pub fn switch(
    theme: &Theme,
    id: (&'static str, usize),
    on: bool,
    enabled: bool,
    on_toggle: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let selector = format!("{}-{}", id.0, id.1);
    let id: ElementId = id.into();
    const WIDTH: f32 = 38.0;
    const KNOB: f32 = 18.0;
    const PAD: f32 = 3.0;
    let track = if on { theme.strong } else { theme.border_strong };
    div()
        .id(id.clone())
        .debug_selector(|| selector)
        .relative()
        .flex_none()
        .w(px(WIDTH))
        .h(px(KNOB + PAD * 2.0))
        .rounded_full()
        .bg(track)
        .when(enabled, |this| {
            this.cursor_pointer()
                .on_click(move |_, window, cx| on_toggle(&!on, window, cx))
        })
        .when(!enabled, |this| this.opacity(0.45))
        .child(
            div()
                .absolute()
                .top(px(PAD))
                .size(px(KNOB))
                .rounded_full()
                .bg(if on { theme.on_strong } else { theme.surface })
                .shadow(vec![
                    BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.25)).blur_radius(px(2.)),
                ])
                .with_spring(
                    ElementId::NamedChild(std::sync::Arc::new(id), "knob".into()),
                    SpringAnimation::new(spring()).to(px(if on { WIDTH - KNOB - PAD } else { PAD })),
                    |this, left| this.left(left),
                ),
        )
}
