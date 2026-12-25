//! Aero Engine desktop editor built with Rune.

mod link;
mod model;
mod theme;
mod ui;

use rune::{App, AppSpec};
use ui::AppState;

fn parse_cli(args: &[String]) -> (String, bool) {
    let mut folder = String::new();
    let mut auto_start = true;
    for a in args {
        if a == "--connect" {
            auto_start = false;
        } else if !a.starts_with('-') && folder.is_empty() {
            folder = a.clone();
        }
    }
    (folder, auto_start)
}

fn main() {
    let args = rune::extra_args();
    let (folder, auto_start) = parse_cli(args);

    let spec = AppSpec::<AppState> {
        min_size: Some((1024.0, 640.0)),
        scenes: ui::scenes(),
        setup: Some(ui::setup),
        poll: Some(ui::poll),
        ..AppSpec::without_init("Aero Editor", (1440.0, 900.0), ui::view)
    };

    App::new_with(spec, move || AppState::new(folder.clone(), auto_start))
        .on_key_capture(ui::on_key_capture)
        .run();
}
