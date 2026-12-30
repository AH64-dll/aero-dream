use super::*;

fn screens(text: &str) -> SharedUi {
    // Several tests at once, each with a file of its own.
    let file = std::env::temp_dir().join(format!("aero-stick-{}-{}.ui", std::process::id(), text.len()));
    std::fs::write(&file, text).unwrap();
    let ui = UiSystem::new(Some(file.clone()));
    assert_eq!(ui.error, None);
    let _ = std::fs::remove_file(file);
    Rc::new(RefCell::new(ui))
}

/// What the game still hears after the left stick went through these places, up and down.
fn moved(ui: &SharedUi, axis: Axis, values: &[f32]) -> usize {
    let events: Vec<Event> = values.iter().map(|v| Event::PadAxis { pad: 0, axis, value: *v }).collect();
    let mut out = Vec::new();
    filter_events(ui, &events, &mut out, [1.0, 1.0]);
    out.len()
}

fn asked(ui: &SharedUi) -> Vec<String> {
    std::mem::take(&mut ui.borrow_mut().pending_events).into_iter().map(|e| e.0).collect()
}

#[test]
fn a_push_of_the_stick_is_one_key() {
    let ui = screens("screen menu pause=1\n key up does=over\n key down does=under\n key left does=before\n text \"Hi\"\n");
    moved(&ui, Axis::LeftY, &[0.1, 0.5, 0.7, 0.9, 1.0, 0.8, 0.55, 0.7, 1.0]);
    assert_eq!(asked(&ui), ["under"], "a tremble on the way back is no second push");
    moved(&ui, Axis::LeftY, &[0.2, 0.0, 0.8]);
    assert_eq!(asked(&ui), ["under"]);
    moved(&ui, Axis::LeftY, &[-1.0]);
    assert_eq!(asked(&ui), ["over"], "from one end to the other between two looks");
    moved(&ui, Axis::LeftX, &[-0.9]);
    moved(&ui, Axis::RightX, &[-0.9]);
    assert_eq!(asked(&ui), ["before"]);
}

#[test]
fn the_stick_walks_where_there_is_no_menu() {
    let ui = screens("screen play\n key up does=wave\n text \"12\"\n");
    assert_eq!(moved(&ui, Axis::LeftY, &[-0.5, -1.0, -0.2]), 3);
    assert_eq!(asked(&ui), [""; 0]);
}
