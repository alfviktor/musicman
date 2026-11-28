#[path = "../../src/audio.rs"]
mod audio;
#[path = "../../src/eq.rs"]
mod eq;
#[path = "../../src/input.rs"]
mod input;
#[path = "../../src/library.rs"]
mod library;
#[path = "../../src/search.rs"]
mod search;
#[path = "../../src/theme.rs"]
mod theme;
#[path = "../../src/view.rs"]
mod view;
#[path = "../../src/workout.rs"]
mod workout;
#[path = "../../src/workspace.rs"]
mod workspace;
use gpui::{prelude::*, *};
#[unsafe(no_mangle)]
pub extern "C" fn musicman_start() {
    Application::with_platform(gpui_ios::current_platform(false)).run(|cx| {
        gpui_ios::ios::set_status_bar_style(gpui_ios::StatusBarContentStyle::Light);
        input::bind(cx);
        let rx = audio::connect();
        cx.open_window(WindowOptions::default(), |_, cx| {
            cx.new(|cx| workspace::Workspace::new(cx, rx))
        })
        .expect("Musicman window");
    });
}
