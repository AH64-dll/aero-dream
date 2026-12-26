//! Aero Engine desktop editor built with Rune.

mod link;
mod link_io;
mod model;
mod theme;
mod ui;
mod viewer;

use rune::{App, AppSpec};
use std::time::Duration;
use ui::AppState;

fn parse_cli(args: &[String]) -> (String, bool, Option<String>) {
    let mut folder = String::new();
    let mut auto_start = true;
    let mut select = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--connect" {
            auto_start = false;
        } else if a == "--select" && i + 1 < args.len() {
            select = Some(args[i + 1].clone());
            i += 1;
        } else if !a.starts_with('-') && folder.is_empty() {
            folder = a.clone();
        }
        i += 1;
    }
    (folder, auto_start, select)
}

fn main() {
    let args = rune::extra_args();
    let (folder, auto_start, initial_select) = parse_cli(args);

    let spec = AppSpec::<AppState> {
        min_size: Some((1024.0, 640.0)),
        scenes: ui::scenes(),
        setup: Some(ui::setup),
        poll: Some(ui::poll),
        ..AppSpec::without_init("Aero Editor", (1440.0, 900.0), ui::view)
    };

    App::new_with(spec, move || {
        let mut st = AppState::new(folder.clone(), auto_start);
        st.initial_select = initial_select.clone();
        st
    })
    .settle_ready(Duration::from_secs(12), |s| {
        if s.demo_mode || s.model.folder.is_empty() {
            return true;
        }
        s.model.shown_frame >= 4
            && !s.model.entities.is_empty()
            && !s.model.schemas.is_empty()
            && s.model.shown_size == s.desired_view_size()
    })
    .on_key_capture(ui::on_key_capture)
    .run();
}
