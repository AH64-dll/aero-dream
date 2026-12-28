//! Aero Engine desktop editor built with Rune.
// Windows would open a black window of text beside it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod link;
mod link_io;
mod model;
mod theme;
mod ui;
mod viewer;

use rune::{App, AppSpec};
use std::time::Duration;
use ui::AppState;

fn parse_cli(args: &[String]) -> (String, bool, Option<String>, Vec<String>) {
    let mut folder = String::new();
    let mut auto_start = true;
    let mut select = None;
    let mut flags = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--connect" {
            auto_start = false;
        } else if a == "--select" && i + 1 < args.len() {
            select = Some(args[i + 1].clone());
            i += 1;
        } else if matches!(a.as_str(), "--land" | "--play") {
            flags.push(a.clone());
        } else if matches!(a.as_str(), "--tab" | "--right" | "--bottom") && i + 1 < args.len() {
            flags.push(format!("{a}={}", args[i + 1]));
            i += 1;
        } else if !a.starts_with('-') && folder.is_empty() {
            // With slashes on every system, as the rest of the editor cuts it.
            folder = if cfg!(windows) { a.replace('\\', "/") } else { a.clone() };
        }
        i += 1;
    }
    (folder, auto_start, select, flags)
}

fn main() {
    let args = rune::extra_args();
    let (folder, auto_start, initial_select, flags) = parse_cli(args);

    let spec = AppSpec::<AppState> {
        min_size: Some((840.0, 480.0)),
        scenes: ui::scenes(),
        setup: Some(ui::setup),
        poll: Some(ui::poll),
        ..AppSpec::without_init("Aero Editor", (1440.0, 900.0), ui::view)
    };

    App::new_with(spec, move || {
        let mut st = AppState::new(folder.clone(), auto_start);
        st.initial_select = initial_select.clone();
        for f in &flags {
            match f.as_str() {
                "--land" => st.model.terrain.active = true,
                "--play" => st.model.play_mode = true,
                "--tab=create" => st.model.left_tab = model::LeftTab::Create,
                "--tab=files" => st.model.left_tab = model::LeftTab::Files,
                "--tab=agents" | "--tab=changes" => st.model.left_tab = model::LeftTab::Changes,
                "--right=tuning" => st.model.right_tab = model::RightTab::Tuning,
                "--bottom=perf" => st.model.bottom_tab = model::BottomTab::Perf,
                "--bottom=log" | "--bottom=issues" => st.model.bottom_tab = model::BottomTab::Log,
                _ => {}
            }
        }
        st
    })
    .settle_ready(Duration::from_secs(14), |s| {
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
