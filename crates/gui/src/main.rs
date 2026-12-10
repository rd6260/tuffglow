//! tuffglow-gui: a window for the ASUS TUF keyboard lighting.

mod app;
mod ipc;
mod keyboard;
mod theme;
mod ui;
mod widgets;

#[cfg(test)]
mod tests;

use gpui::{
    App, AppContext, AssetSource, Bounds, QuitMode, SharedString, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};
use std::borrow::Cow;

/// Files compiled into the binary.
struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let bytes: &'static [u8] = match path {
            "icons/sun.svg" => include_bytes!("../assets/icons/sun.svg"),
            "icons/moon.svg" => include_bytes!("../assets/icons/moon.svg"),
            "icons/monitor.svg" => include_bytes!("../assets/icons/monitor.svg"),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(bytes)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(["icons/sun.svg", "icons/moon.svg", "icons/monitor.svg"]
            .into_iter()
            .filter(|p| p.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

const FONTS: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Inter-Bold.ttf"),
];

fn main() {
    gpui_platform::application()
        .with_assets(Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            if let Err(err) = cx
                .text_system()
                .add_fonts(FONTS.iter().map(|font| Cow::Borrowed(*font)).collect())
            {
                eprintln!("tuffglow-gui: couldn't load the bundled fonts: {err:#}");
            }

            let bounds = Bounds::centered(None, size(px(1000.), px(800.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(980.), px(600.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("TuffGlow".into()),
                    ..Default::default()
                }),
                app_id: Some("tuffglow".to_owned()),
                ..Default::default()
            };
            let opened = cx.open_window(options, |window, cx| {
                let (commands, events) = ipc::start();
                cx.new(|cx| app::Tuffglow::new(window, cx, commands, events))
            });
            cx.spawn(async move |cx| {
                if let Err(err) = opened.await {
                    eprintln!("tuffglow-gui: couldn't open a window: {err:#}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
            cx.activate(true);
        });
}
