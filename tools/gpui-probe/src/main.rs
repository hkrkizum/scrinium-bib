//! Opens one native window and reports the adapter selected by GPUI.
use std::time::Duration;

use gpui::{
    App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};

struct Probe;

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let panel = div()
            .size_full()
            .p_4()
            .bg(rgb(0xf5f5f5))
            .text_color(rgb(0x182737));
        #[cfg(target_os = "linux")]
        let panel = panel.font_family("BIZ UDPGothic");
        panel.child("scrinium-bib • 日本語の文献管理")
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    {
        let display = ["WAYLAND_DISPLAY", "DISPLAY"]
            .iter()
            .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()));
        if !display || std::env::var_os("GPUI_HEADLESS").is_some() {
            eprintln!(
                "GPUI requires an active Wayland or X11 session. Check WSLg and GPUI_HEADLESS."
            );
            std::process::exit(1);
        }
    }

    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(340.), px(100.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        let opening = cx.open_window(options, |window, cx| {
            window.on_next_frame(|window, cx| {
                if let Some(info) = window.gpu_specs() {
                    println!(
                        "GPUI device = {}, software = {}",
                        info.device_name, info.is_software_emulated
                    );
                } else {
                    println!("GPUI frame ready, adapter information unavailable");
                }
                cx.spawn(async |cx| {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
            cx.new(|_| Probe)
        });
        cx.spawn(async move |_| {
            if let Err(err) = opening.await {
                eprintln!("GPUI could not open a window: {err:#}");
                std::process::exit(1);
            }
        })
        .detach();
    });
}
