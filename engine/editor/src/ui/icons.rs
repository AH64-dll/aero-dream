//! Extra crisp 16×16 vector icons for visibility, lock, prefabs, weather, terrain, and palette.

use rune::{Color, LineCap, Path, Shape};

pub fn icon_eye(open: bool, c: Color) -> Shape {
    let top = Path::new().move_to([2.0, 8.0]).quad_to([8.0, 3.0], [14.0, 8.0]);
    let bot = Path::new().move_to([2.0, 8.0]).quad_to([8.0, 13.0], [14.0, 8.0]);
    let mut sh = Shape::new()
        .stroke_path(&top, 1.35, LineCap::Round, c)
        .stroke_path(&bot, 1.35, LineCap::Round, c);
    if open {
        let mut pupil = Vec::with_capacity(12);
        for i in 0..12 {
            let a = i as f32 * std::f32::consts::TAU / 12.0;
            pupil.push([8.0 + a.cos() * 2.1, 8.0 + a.sin() * 2.1]);
        }
        sh = sh.fill(pupil, c);
    } else {
        sh = sh.line([3.0, 13.0], [13.0, 3.0], 1.4, LineCap::Round, c);
    }
    sh.view_box(16.0, 16.0)
}

pub fn icon_lock(locked: bool, c: Color) -> Shape {
    let body = Path::new()
        .move_to([3.5, 7.5])
        .line_to([12.5, 7.5])
        .line_to([12.5, 13.5])
        .line_to([3.5, 13.5])
        .close();
    let arch = if locked {
        Path::new()
            .move_to([5.2, 7.5])
            .line_to([5.2, 5.2])
            .quad_to([5.2, 2.5], [8.0, 2.5])
            .quad_to([10.8, 2.5], [10.8, 5.2])
            .line_to([10.8, 7.5])
    } else {
        Path::new()
            .move_to([5.2, 7.5])
            .line_to([5.2, 4.8])
            .quad_to([5.2, 2.3], [8.0, 2.3])
            .quad_to([10.8, 2.3], [10.8, 4.8])
    };
    let mut sh = Shape::new().stroke_path(&arch, 1.4, LineCap::Round, c);
    if locked {
        sh = sh.fill_path(&body, c);
    } else {
        sh = sh.stroke_path(&body, 1.3, LineCap::Round, c);
    }
    sh.view_box(16.0, 16.0)
}

pub fn icon_prefab(c: Color) -> Shape {
    let sq1 = Path::new().move_to([2.5, 2.5]).line_to([7.2, 2.5]).line_to([7.2, 7.2]).line_to([2.5, 7.2]).close();
    let sq2 = Path::new().move_to([8.8, 2.5]).line_to([13.5, 2.5]).line_to([13.5, 7.2]).line_to([8.8, 7.2]).close();
    let sq3 = Path::new().move_to([2.5, 8.8]).line_to([7.2, 8.8]).line_to([7.2, 13.5]).line_to([2.5, 13.5]).close();
    let sq4 = Path::new().move_to([8.8, 8.8]).line_to([13.5, 8.8]).line_to([13.5, 13.5]).line_to([8.8, 13.5]).close();
    Shape::new()
        .stroke_path(&sq1, 1.3, LineCap::Round, c)
        .stroke_path(&sq2, 1.3, LineCap::Round, c)
        .stroke_path(&sq3, 1.3, LineCap::Round, c)
        .fill_path(&sq4, c)
        .view_box(16.0, 16.0)
}

pub fn icon_sun(c: Color) -> Shape {
    let mut disk = Vec::with_capacity(14);
    for i in 0..14 {
        let a = i as f32 * std::f32::consts::TAU / 14.0;
        disk.push([8.0 + a.cos() * 3.0, 8.0 + a.sin() * 3.0]);
    }
    let mut sh = Shape::new().fill(disk, c);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        sh = sh.line(
            [8.0 + a.cos() * 4.9, 8.0 + a.sin() * 4.9],
            [8.0 + a.cos() * 6.7, 8.0 + a.sin() * 6.7],
            1.35,
            LineCap::Round,
            c,
        );
    }
    sh.view_box(16.0, 16.0)
}

pub fn icon_cloud(c: Color) -> Shape {
    let p = Path::new()
        .move_to([4.0, 12.0])
        .line_to([12.0, 12.0])
        .quad_to([14.5, 12.0], [14.2, 9.5])
        .quad_to([14.0, 7.2], [11.5, 7.2])
        .quad_to([10.5, 3.8], [7.2, 4.4])
        .quad_to([4.6, 4.8], [4.4, 7.6])
        .quad_to([1.8, 7.8], [1.8, 10.0])
        .quad_to([1.8, 12.0], [4.0, 12.0])
        .close();
    Shape::new().stroke_path(&p, 1.35, LineCap::Round, c).view_box(16.0, 16.0)
}

pub fn icon_rain(c: Color) -> Shape {
    let p = Path::new()
        .move_to([3.8, 9.5])
        .line_to([12.2, 9.5])
        .quad_to([14.2, 9.5], [13.8, 7.3])
        .quad_to([13.2, 5.4], [11.2, 5.4])
        .quad_to([10.0, 2.5], [7.0, 3.2])
        .quad_to([4.8, 3.7], [4.6, 5.9])
        .quad_to([2.2, 6.2], [2.2, 7.9])
        .quad_to([2.2, 9.5], [3.8, 9.5]);
    Shape::new()
        .stroke_path(&p, 1.25, LineCap::Round, c)
        .line([5.2, 11.4], [4.4, 14.0], 1.25, LineCap::Round, c)
        .line([8.5, 11.4], [7.7, 14.0], 1.25, LineCap::Round, c)
        .line([11.8, 11.4], [11.0, 14.0], 1.25, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

pub fn icon_snow(c: Color) -> Shape {
    Shape::new()
        .line([8.0, 2.2], [8.0, 13.8], 1.3, LineCap::Round, c)
        .line([2.8, 5.1], [13.2, 10.9], 1.3, LineCap::Round, c)
        .line([2.8, 10.9], [13.2, 5.1], 1.3, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

pub fn icon_mountain(c: Color) -> Shape {
    let p = Path::new()
        .move_to([1.8, 13.0])
        .line_to([6.2, 4.5])
        .line_to([9.0, 9.2])
        .line_to([11.0, 6.4])
        .line_to([14.2, 13.0])
        .close();
    Shape::new().stroke_path(&p, 1.35, LineCap::Round, c).view_box(16.0, 16.0)
}

pub fn icon_person(c: Color) -> Shape {
    let mut head = Vec::with_capacity(12);
    for i in 0..12 {
        let a = i as f32 * std::f32::consts::TAU / 12.0;
        head.push([8.0 + a.cos() * 2.5, 4.6 + a.sin() * 2.5]);
    }
    let body = Path::new()
        .move_to([3.4, 13.5])
        .quad_to([3.8, 9.0], [8.0, 9.0])
        .quad_to([12.2, 9.0], [12.6, 13.5]);
    Shape::new()
        .fill(head, c)
        .stroke_path(&body, 1.5, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

pub fn icon_light(c: Color) -> Shape {
    let mut bulb = Vec::with_capacity(14);
    for i in 0..14 {
        let a = i as f32 * std::f32::consts::TAU / 14.0;
        bulb.push([8.0 + a.cos() * 3.8, 6.5 + a.sin() * 3.8]);
    }
    Shape::new()
        .stroke(bulb, 1.35, c)
        .line([6.2, 11.4], [9.8, 11.4], 1.4, LineCap::Round, c)
        .line([6.8, 13.6], [9.2, 13.6], 1.4, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

pub fn icon_spark(c: Color) -> Shape {
    let p = Path::new()
        .move_to([8.0, 1.8])
        .line_to([9.6, 6.4])
        .line_to([14.2, 8.0])
        .line_to([9.6, 9.6])
        .line_to([8.0, 14.2])
        .line_to([6.4, 9.6])
        .line_to([1.8, 8.0])
        .line_to([6.4, 6.4])
        .close();
    Shape::new().fill_path(&p, c).view_box(16.0, 16.0)
}

pub fn icon_sphere(c: Color) -> Shape {
    let mut pts = Vec::with_capacity(18);
    for i in 0..18 {
        let a = i as f32 * std::f32::consts::TAU / 18.0;
        pts.push([8.0 + a.cos() * 5.5, 8.0 + a.sin() * 5.5]);
    }
    let eq = Path::new().move_to([2.6, 8.0]).quad_to([8.0, 10.6], [13.4, 8.0]);
    Shape::new()
        .stroke(pts, 1.35, c)
        .stroke_path(&eq, 1.1, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

pub fn icon_paste(c: Color) -> Shape {
    let board = Path::new()
        .move_to([3.5, 4.0]).line_to([12.5, 4.0]).line_to([12.5, 13.5]).line_to([3.5, 13.5]).close();
    let clip = Path::new().move_to([6.0, 2.5]).line_to([10.0, 2.5]).line_to([10.0, 5.0]).line_to([6.0, 5.0]).close();
    Shape::new()
        .stroke_path(&board, 1.35, LineCap::Round, c)
        .fill_path(&clip, c)
        .view_box(16.0, 16.0)
}

pub fn icon_words(c: Color) -> Shape {
    let p = Path::new()
        .move_to([2.5, 3.0]).line_to([13.5, 3.0]).line_to([13.5, 10.5])
        .line_to([7.5, 10.5]).line_to([4.5, 13.5]).line_to([4.5, 10.5]).line_to([2.5, 10.5]).close();
    Shape::new().stroke_path(&p, 1.3, LineCap::Round, c).view_box(16.0, 16.0)
}

pub fn icon_world(c: Color) -> Shape {
    let p = Path::new()
        .move_to([2.5, 8.0]).line_to([8.0, 3.2]).line_to([13.5, 8.0])
        .move_to([4.2, 7.6]).line_to([4.2, 13.2]).line_to([11.8, 13.2]).line_to([11.8, 7.6]);
    Shape::new().stroke_path(&p, 1.35, LineCap::Round, c).view_box(16.0, 16.0)
}

pub fn icon_ai(c: Color) -> Shape {
    let body = Path::new()
        .move_to([3.2, 5.5]).line_to([12.8, 5.5]).line_to([12.8, 12.5]).line_to([3.2, 12.5]).close();
    Shape::new()
        .line([8.0, 2.5], [8.0, 5.5], 1.4, LineCap::Round, c)
        .stroke_path(&body, 1.35, LineCap::Round, c)
        .line([5.8, 9.0], [6.8, 9.0], 1.8, LineCap::Round, c)
        .line([9.2, 9.0], [10.2, 9.0], 1.8, LineCap::Round, c)
        .view_box(16.0, 16.0)
}

#[allow(dead_code)]
pub fn icon_warning(c: Color) -> Shape {
    let p = Path::new().move_to([8.0, 2.5]).line_to([14.0, 13.2]).line_to([2.0, 13.2]).close();
    Shape::new()
        .stroke_path(&p, 1.35, LineCap::Round, c)
        .line([8.0, 6.2], [8.0, 9.8], 1.4, LineCap::Round, c)
        .line([8.0, 11.4], [8.0, 11.7], 1.6, LineCap::Round, c)
        .view_box(16.0, 16.0)
}
