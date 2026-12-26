//! Left-dock `Create` palette: ready-made shapes, people with words, furniture, lamps, FX, sounds, AI.

use crate::model::math::Vec3;
use crate::model::palette::{PaletteCategory, PaletteItem, palette_items};
use crate::theme;
use crate::ui::AppState;
use crate::ui::icons::{icon_ai, icon_light, icon_person, icon_spark, icon_sphere, icon_words, icon_world};
use rune::{Color, Cursor, El, canvas, col, el, row, text, text_input};

#[derive(Clone, Debug)]
pub struct PaletteDrag {
    pub item_id: &'static str,
    pub speech: String,
}

pub fn view(s: &AppState) -> El {
    let q = s.model.palette_search.trim().to_ascii_lowercase();
    let cat = s.model.palette_cat;

    let search = row()
        .w_full()
        .h(28.0)
        .px(6.0)
        .gap(4.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
        .child(
            text_input(&s.palette_search_edit, theme::mono(11.0, 400.0))
                .key("pal-search")
                .label("Search palette")
                .single_line()
                .grow(1.0)
                .h(20.0)
                .px(5.0)
                .radius(3.0)
                .fill(theme::WELL)
                .border_sides([1.0; 4], theme::BORDER)
                .color(theme::TEXT)
                .placeholder("Search items...", theme::TEXT_MUTE)
                .on_edit(|s: &mut AppState| &mut s.palette_search_edit),
        );

    let mut cats = row()
        .w_full()
        .padding(4.0)
        .gap(3.0)
        .flex_wrap()
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER);
    for c in PaletteCategory::TABS {
        let active = cat == c;
        cats = cats.child(
            el().key(format!("pcat-{}", c.label()))
                .h(18.0)
                .px(5.0)
                .radius(3.0)
                .fill(if active { theme::ACCENT_SOFT } else { theme::SURFACE })
                .hover_fill(if active { theme::ACCENT_SOFT } else { theme::HOVER })
                .border_sides([1.0; 4], if active { theme::ACCENT_LINE } else { theme::BORDER })
                .center()
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut AppState| s.model.palette_cat = c)
                .child(
                    text(c.label())
                        .font(theme::ui(9.5, if active { 600.0 } else { 500.0 }))
                        .color(if active { theme::ACCENT } else { theme::TEXT_DIM }),
                ),
        );
    }

    let words_bar = if cat == PaletteCategory::People {
        row()
            .w_full()
            .h(26.0)
            .px(6.0)
            .gap(4.0)
            .items_center()
            .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
            .child(text("Say").font(theme::ui(10.0, 500.0)).color(theme::TEXT_MUTE))
            .child(
                text_input(&s.palette_speech_edit, theme::ui(10.5, 400.0))
                    .key("pal-speech")
                    .label("Words for person or sign")
                    .single_line()
                    .grow(1.0)
                    .h(18.0)
                    .px(5.0)
                    .radius(3.0)
                    .fill(theme::WELL)
                    .border_sides([1.0; 4], theme::BORDER)
                    .color(theme::TEXT)
                    .placeholder("Hello!", theme::TEXT_MUTE)
                    .on_edit(|s: &mut AppState| &mut s.palette_speech_edit),
            )
    } else {
        el()
    };

    let items: Vec<&'static PaletteItem> = palette_items()
        .iter()
        .filter(|it| cat == PaletteCategory::All || it.category == cat)
        .filter(|it| {
            q.is_empty()
                || it.name.to_ascii_lowercase().contains(&q)
                || it.id.contains(&q)
                || it.hint.to_ascii_lowercase().contains(&q)
        })
        .collect();

    let mut list = col().w_full().padding(5.0).gap(3.0);
    if items.is_empty() {
        list = list.child(
            el().padding(10.0).child(
                text("No matching items.").font(theme::ui(11.0, 400.0)).color(theme::TEXT_MUTE),
            ),
        );
    }
    for it in items {
        let drag = PaletteDrag {
            item_id: it.id,
            speech: s.model.palette_speech.clone(),
        };
        let item_id = it.id;
        let icon_sh = item_icon(it.icon);
        list = list.child(
            row()
                .key(format!("pal-{}", it.id))
                .w_full()
                .h(36.0)
                .px(6.0)
                .gap(7.0)
                .items_center()
                .radius(4.0)
                .fill(theme::SURFACE)
                .hover_fill(theme::HOVER)
                .border_sides([1.0; 4], theme::BORDER)
                .hover_border(theme::BORDER_STRONG)
                .cursor(Cursor::Pointer)
                .drag_payload(drag)
                .drag_preview_label(it.name)
                .on_press(move |s: &mut AppState| {
                    let pos = s.placement_point_ahead();
                    s.spawn_palette_item(item_id, pos);
                })
                .child(
                    el().size(24.0, 24.0)
                        .radius(4.0)
                        .fill(theme::WELL)
                        .border_sides([1.0; 4], theme::BORDER)
                        .center()
                        .child(canvas(icon_sh).size(13.0, 13.0)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(text(it.name).font(theme::ui(11.0, 500.0)).color(theme::TEXT).truncate())
                        .child(text(it.hint).font(theme::ui(9.5, 400.0)).color(theme::TEXT_MUTE).truncate()),
                ),
        );
    }

    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(search)
        .child(cats)
        .child(words_bar)
        .child(
            el().px(8.0)
                .py(3.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], theme::BORDER)
                .child(
                    text("Drag into view or click to spawn")
                        .font(theme::ui(9.5, 400.0))
                        .color(theme::TEXT_MUTE),
                ),
        )
        .child(
            el().key("palette-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(rune::ScrollSpec::default())
                .child(list),
        )
}

fn item_icon(kind: &str) -> rune::Shape {
    match kind {
        "cube" => theme::icon_cube(theme::ACCENT),
        "ball" => icon_sphere(theme::ACCENT),
        "person" => icon_person(theme::ACCENT),
        "words" => icon_words(theme::TEXT_DIM),
        "world" => icon_world(theme::TEXT_DIM),
        "light" => icon_light(theme::WARN),
        "fx" => icon_spark(theme::ACCENT),
        "audio" => theme::icon_audio(theme::OK),
        "ai" => icon_ai(theme::WARN),
        _ => theme::icon_cube(Color::WHITE),
    }
}

#[allow(dead_code)]
pub fn default_spawn_pos(cam_pos: Vec3, cam_fwd: Vec3) -> Vec3 {
    let flat_fwd = Vec3::new(cam_fwd.x, 0.0, cam_fwd.z).normalize_or(Vec3::new(0.0, 0.0, -1.0));
    Vec3::new(cam_pos.x + flat_fwd.x * 5.0, 0.0, cam_pos.z + flat_fwd.z * 5.0)
}
