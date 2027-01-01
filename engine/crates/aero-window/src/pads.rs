//! Game pads, straight from Linux' input devices. The desktop lets whoever sits at the computer open them.
use crate::system::{close, is_ready};
use crate::{Axis, Button, Event};
use std::ffi::{c_char, c_int, c_ulong, c_void};
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn open(path: *const c_char, how: c_int) -> c_int;
    fn read(file: c_int, to: *mut c_void, size: usize) -> isize;
    fn write(file: c_int, from: *const c_void, size: usize) -> isize;
    fn ioctl(file: c_int, what: c_ulong, to: *mut c_void) -> c_int;
}

const FOLDER: &str = "/dev/input";
/// How often new pads are looked for.
const LOOK: Duration = Duration::from_millis(1000);

const SYN: u16 = 0;
const KEY: u16 = 1;
const ABS: u16 = 3;
const FF: u16 = 0x15;
const DROPPED: u16 = 3;
const SOUTH: u16 = 0x130;
/// Older and cheap pads only number their buttons, from here on.
const FIRST: u16 = 0x120;
/// The most common order is that of the first pads for consoles: triangle, circle, cross, square.
const NUMBERED: [Button; 12] = [
    Button::North, Button::East, Button::South, Button::West, Button::LeftShoulder, Button::RightShoulder, Button::LeftShoulder,
    Button::RightShoulder, Button::Back, Button::Start, Button::LeftStick, Button::RightStick,
];
/// Logitech begins with its blue X on the left.
const LOGITECH: [Button; 4] = [Button::West, Button::South, Button::East, Button::North];

/// `struct input_event`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Raw {
    seconds: i64,
    micros: i64,
    kind: u16,
    code: u16,
    value: i32,
}

/// `struct input_absinfo`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Range {
    value: i32,
    least: i32,
    most: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

/// What a number from the device stands for.
struct Shape {
    ranges: [Range; 18],
    /// It has a second pair of sticks at Z and RZ, and its triggers elsewhere.
    z_is_stick: bool,
    /// It tells X and Y the other way round, as the driver for Xbox pads does.
    swapped: bool,
    /// Its triggers are buttons only.
    flat_triggers: bool,
    /// Its buttons have numbers instead of places. Logitech's have an order of their own.
    numbered: Option<bool>,
}

/// Whether X and Y come the other way round: Linux calls them north and west, and drivers that copy the letters of an Xbox pad
/// mean west and north. Those for pads of Sony and Nintendo go by the place.
fn is_swapped(driver: &str, maker: &str, name: &str, has_gas: bool) -> bool {
    let name = name.to_ascii_lowercase();
    let is_placed = ["054c", "057e"].contains(&maker) && !driver.is_empty() && driver != "hid-generic";
    let is_xbox = driver == "xpad" || ["045e", "28de"].contains(&maker) || ["x-box", "xbox", "x360", "xinput"].iter().any(|n| name.contains(n));
    // With a pedal for gas it is one for phones, which have the letters of an Xbox pad too.
    !is_placed && (is_xbox || has_gas)
}

const Z: usize = 2;
const RIGHT_X: usize = 3;
const RZ: usize = 5;
const GAS: usize = 9;
const BRAKE: usize = 10;
const HAT_X: usize = 16;

impl Shape {
    fn has(&self, axis: usize) -> bool {
        self.ranges[axis].most > self.ranges[axis].least
    }

    fn new(ranges: [Range; 18], swapped: bool) -> Shape {
        let mut s = Shape { ranges, z_is_stick: false, swapped, flat_triggers: false, numbered: None };
        s.z_is_stick = !s.has(RIGHT_X) && s.has(Z) && s.has(RZ);
        s.flat_triggers = if s.z_is_stick { !s.has(GAS) || !s.has(BRAKE) } else { !s.has(Z) || !s.has(RZ) };
        s
    }

    fn axis(&self, code: usize) -> Option<Axis> {
        Some(match code {
            0 => Axis::LeftX,
            1 => Axis::LeftY,
            // Cheap ones have a third axis that is the first once more, and then the right stick.
            Z if self.numbered.is_some() && self.has(RIGHT_X) => return None,
            RZ if self.numbered.is_some() && self.has(4) => return None,
            RZ if self.numbered.is_some() => Axis::RightY,
            Z if self.z_is_stick => Axis::RightX,
            RZ if self.z_is_stick => Axis::RightY,
            Z | BRAKE => Axis::LeftTrigger,
            RZ | GAS => Axis::RightTrigger,
            RIGHT_X => Axis::RightX,
            4 => Axis::RightY,
            _ => return None,
        })
    }

    fn button(&self, code: u16) -> Option<Button> {
        if let Some(is_logitech) = self.numbered {
            // Buttons 6 and 7 are the triggers.
            let number = code.checked_sub(FIRST).filter(|n| ![6, 7].contains(n))? as usize;
            return if is_logitech { LOGITECH.get(number) } else { None }.or(NUMBERED.get(number)).copied();
        }
        Some(match code {
            SOUTH => Button::South,
            0x131 => Button::East,
            0x133 => if self.swapped { Button::West } else { Button::North },
            0x134 => if self.swapped { Button::North } else { Button::West },
            0x136 => Button::LeftShoulder,
            0x137 => Button::RightShoulder,
            0x13a => Button::Back,
            0x13b => Button::Start,
            0x13c => Button::Guide,
            0x13d => Button::LeftStick,
            0x13e => Button::RightStick,
            0x220 => Button::Up,
            0x221 => Button::Down,
            0x222 => Button::Left,
            0x223 => Button::Right,
            _ => return None,
        })
    }

    /// One change as events. A cross that is a stick may let go of one side and press the other at once.
    fn decode(&self, pad: u32, raw: &Raw, held: &mut u32, out: &mut Vec<Event>) {
        let mut press = |button: Button, down: bool| {
            let bit = 1 << button as u32;
            if (*held & bit != 0) != down {
                *held ^= bit;
                out.push(Event::PadButton { pad, button, down });
            }
        };
        match (raw.kind, raw.code) {
            // 2 is a repeat.
            (KEY, code) if raw.value < 2 => {
                let down = raw.value == 1;
                match (self.button(code), code) {
                    (Some(button), _) => press(button, down),
                    (None, 0x138 | 0x139 | 0x126 | 0x127) if self.flat_triggers => {
                        let axis = if code & 1 == 0 { Axis::LeftTrigger } else { Axis::RightTrigger };
                        out.push(Event::PadAxis { pad, axis, value: down as u32 as f32 });
                    }
                    _ => {}
                }
            }
            (ABS, code) if (HAT_X..HAT_X + 2).contains(&(code as usize)) => {
                let (less, more) = if code as usize == HAT_X { (Button::Left, Button::Right) } else { (Button::Up, Button::Down) };
                press(less, raw.value < 0);
                press(more, raw.value > 0);
            }
            (ABS, code) => {
                let Some(axis) = self.axis(code as usize).filter(|_| self.has(code as usize)) else { return };
                let r = &self.ranges[code as usize];
                let part = ((raw.value as f64 - r.least as f64) / (r.most as f64 - r.least as f64)).clamp(0.0, 1.0) as f32;
                let is_trigger = matches!(axis, Axis::LeftTrigger | Axis::RightTrigger);
                out.push(Event::PadAxis { pad, axis, value: if is_trigger { part } else { part * 2.0 - 1.0 } });
            }
            _ => {}
        }
    }
}

struct Pad {
    id: u32,
    file: c_int,
    name: String,
    shape: Shape,
    held: u32,
    /// The device's number for our rumble, or -1 before the first.
    effect: i16,
}

#[derive(Default)]
pub struct Pads {
    pads: Vec<Pad>,
    /// Devices that aren't pads, so that they are not opened again and again.
    others: Vec<String>,
    looked: Option<Instant>,
    next: u32,
}

/// `_IOR('E', what, size)`.
fn ask(what: c_ulong, size: usize) -> c_ulong {
    2 << 30 | (size as c_ulong) << 16 | 0x45 << 8 | what
}

impl Pads {
    /// What happened since the last call.
    pub fn poll(&mut self, out: &mut Vec<Event>) {
        if self.looked.map_or(true, |t| t.elapsed() > LOOK) {
            self.looked = Some(Instant::now());
            self.look(out);
        }
        let mut gone = Vec::new();
        for pad in &mut self.pads {
            // More than that in one picture is a broken device.
            for _ in 0..64 {
                let mut raws = [Raw::default(); 32];
                let size = size_of::<Raw>();
                let got = if is_ready(pad.file, 0) { unsafe { read(pad.file, raws.as_mut_ptr() as *mut c_void, 32 * size) } } else { break };
                if got <= 0 {
                    gone.push(pad.id);
                    break;
                }
                for raw in &raws[..got as usize / size] {
                    if (raw.kind, raw.code) == (SYN, DROPPED) {
                        pad.read_all(out);
                    } else {
                        pad.shape.decode(pad.id, raw, &mut pad.held, out);
                    }
                }
            }
        }
        for id in gone {
            if let Some(i) = self.pads.iter().position(|p| p.id == id) {
                unsafe { close(self.pads.remove(i).file) };
                out.push(Event::Pad { pad: id, connected: false });
            }
        }
    }

    fn look(&mut self, out: &mut Vec<Event>) {
        let Ok(files) = std::fs::read_dir(FOLDER) else { return };
        let mut there: Vec<String> = files.flatten().filter_map(|f| f.file_name().to_str().map(String::from)).collect();
        there.retain(|name| name.starts_with("event"));
        // Its number may come back as another device.
        self.others.retain(|name| there.contains(name));
        there.sort();
        for name in there {
            if self.others.contains(&name) || self.pads.iter().any(|p| p.name == name) {
                continue;
            }
            match Pad::open(&name, self.next) {
                Tried::Pad(mut pad) => {
                    self.next += 1;
                    out.push(Event::Pad { pad: pad.id, connected: true });
                    pad.read_all(out);
                    self.pads.push(pad);
                }
                Tried::Other => self.others.push(name),
                // Permission comes a moment after the device.
                Tried::Closed => {}
            }
        }
    }

    /// Shakes all pads: slow and strong, fast and light, each from 0 to 1.
    pub fn rumble(&mut self, slow: f32, fast: f32, seconds: f32) {
        self.pads.iter_mut().for_each(|p| p.rumble(slow, fast, seconds));
    }
}

enum Tried {
    Pad(Pad),
    Other,
    Closed,
}

impl Pad {
    fn open(name: &str, id: u32) -> Tried {
        let Ok(path) = crate::system::c_text(&format!("{FOLDER}/{name}")) else { return Tried::Other };
        const READ_WRITE: c_int = 0o2;
        const NO_WAIT: c_int = 0o4000;
        const NOT_FOR_CHILDREN: c_int = 0o2000000;
        // Without writing it still plays, but never rumbles.
        let mut file = unsafe { open(path.as_ptr(), READ_WRITE | NO_WAIT | NOT_FOR_CHILDREN) };
        if file < 0 {
            file = unsafe { open(path.as_ptr(), NO_WAIT | NOT_FOR_CHILDREN) };
        }
        if file < 0 {
            return Tried::Closed;
        }
        let mut keys = [0u8; 96];
        let got = unsafe { ioctl(file, ask(0x20 + KEY as c_ulong, keys.len()), keys.as_mut_ptr() as *mut c_void) };
        let has_key = |code: u16| got >= 0 && keys[code as usize / 8] >> (code % 8) & 1 == 1;
        // A joystick has fewer buttons than these.
        let is_numbered = !has_key(SOUTH) && (FIRST..FIRST + 10).all(has_key);
        if !has_key(SOUTH) && !is_numbered {
            unsafe { close(file) };
            return Tried::Other;
        }
        let mut has = [0u8; 8];
        unsafe { ioctl(file, ask(0x20 + ABS as c_ulong, has.len()), has.as_mut_ptr() as *mut c_void) };
        let mut ranges = [Range::default(); 18];
        for (i, range) in ranges.iter_mut().enumerate().filter(|(i, _)| has[i / 8] >> (i % 8) & 1 == 1) {
            unsafe { ioctl(file, ask(0x40 + i as c_ulong, size_of::<Range>()), range as *mut Range as *mut c_void) };
        }
        let driver = std::fs::read_link(format!("/sys/class/input/{name}/device/device/driver")).ok();
        let driver = driver.as_ref().and_then(|d| d.file_name()).and_then(|d| d.to_str()).unwrap_or("").to_string();
        let about = |what: &str| std::fs::read_to_string(format!("/sys/class/input/{name}/device/{what}")).unwrap_or_default().trim().to_string();
        let maker = about("id/vendor");
        let has_gas = [GAS, BRAKE].iter().all(|i| ranges[*i].most > ranges[*i].least);
        let mut shape = Shape::new(ranges, is_swapped(&driver, &maker, &about("name"), has_gas));
        if is_numbered {
            (shape.numbered, shape.flat_triggers) = (Some(maker == "046d"), true);
        }
        Tried::Pad(Pad { id, file, name: name.into(), shape, held: 0, effect: -1 })
    }

    /// How everything stands: when it is new, and after the system lost some changes.
    fn read_all(&mut self, out: &mut Vec<Event>) {
        for i in 0..18 {
            if !self.shape.has(i) {
                continue;
            }
            let mut now = Range::default();
            if unsafe { ioctl(self.file, ask(0x40 + i as c_ulong, size_of::<Range>()), &mut now as *mut Range as *mut c_void) } >= 0 {
                let raw = Raw { kind: ABS, code: i as u16, value: now.value, ..Raw::default() };
                self.shape.decode(self.id, &raw, &mut self.held, out);
            }
        }
        let mut keys = [0u8; 96];
        if unsafe { ioctl(self.file, ask(0x18, keys.len()), keys.as_mut_ptr() as *mut c_void) } >= 0 {
            let has_hat = self.shape.has(HAT_X);
            for code in (FIRST..0x13f).chain(0x220..if has_hat { 0x220 } else { 0x224 }) {
                let value = (keys[code as usize / 8] >> (code % 8) & 1) as i32;
                self.shape.decode(self.id, &Raw { kind: KEY, code, value, ..Raw::default() }, &mut self.held, out);
            }
        }
    }

    fn rumble(&mut self, slow: f32, fast: f32, seconds: f32) {
        let level = |v: f32| (v.clamp(0.0, 1.0) * 65535.0) as u16;
        // `struct ff_effect`: kind, number, direction, trigger, length and delay, then the two motors.
        let mut effect = [0u16; 24];
        effect[0] = 0x50;
        effect[1] = self.effect as u16;
        effect[5] = (seconds.clamp(0.0, 10.0) * 1000.0) as u16;
        (effect[8], effect[9]) = (level(slow), level(fast));
        // `_IOW('E', 0x80, struct ff_effect)`. A pad that can't rumble says no.
        let send = 1 << 30 | (size_of::<[u16; 24]>() as c_ulong) << 16 | 0x45 << 8 | 0x80;
        if unsafe { ioctl(self.file, send, effect.as_mut_ptr() as *mut c_void) } < 0 {
            return;
        }
        self.effect = effect[1] as i16;
        let go = Raw { kind: FF, code: effect[1], value: 1, ..Raw::default() };
        unsafe { write(self.file, &go as *const Raw as *const c_void, size_of::<Raw>()) };
    }
}

impl Drop for Pads {
    fn drop(&mut self) {
        self.pads.iter().for_each(|p| unsafe {
            close(p.file);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(axes: &[(usize, i32, i32)], swapped: bool) -> Shape {
        let mut ranges = [Range::default(); 18];
        axes.iter().for_each(|(i, least, most)| ranges[*i] = Range { least: *least, most: *most, ..Range::default() });
        Shape::new(ranges, swapped)
    }

    fn says(shape: &Shape, all: &[(u16, u16, i32)]) -> Vec<Event> {
        let (mut held, mut out) = (0, Vec::new());
        all.iter().for_each(|(kind, code, value)| shape.decode(3, &Raw { kind: *kind, code: *code, value: *value, ..Raw::default() }, &mut held, &mut out));
        out
    }

    #[test]
    fn an_xbox_pad() {
        let s = shape(&[(0, -32768, 32767), (1, -32768, 32767), (2, 0, 1023), (3, -32768, 32767), (4, -32768, 32767), (5, 0, 1023), (16, -1, 1), (17, -1, 1)], true);
        let press = |button, down| Event::PadButton { pad: 3, button, down };
        let axis = |axis, value| Event::PadAxis { pad: 3, axis, value };
        assert_eq!(says(&s, &[(KEY, 0x130, 1), (KEY, 0x130, 2), (KEY, 0x133, 1), (KEY, 0x138, 1)]), [press(Button::South, true), press(Button::West, true)]);
        assert_eq!(says(&s, &[(ABS, 5, 1023), (ABS, 2, 0), (ABS, 0, -32768)]), [axis(Axis::RightTrigger, 1.0), axis(Axis::LeftTrigger, 0.0), axis(Axis::LeftX, -1.0)]);
        // From left to right without the middle.
        let cross = says(&s, &[(ABS, 16, -1), (ABS, 16, 1), (ABS, 16, 0), (ABS, 17, -1)]);
        assert_eq!(cross, [press(Button::Left, true), press(Button::Left, false), press(Button::Right, true), press(Button::Right, false), press(Button::Up, true)]);
    }

    #[test]
    fn pads_that_name_their_sticks_otherwise() {
        // As cheap USB pads do, and those for phones.
        let old = shape(&[(0, 0, 255), (1, 0, 255), (2, 0, 255), (5, 0, 255)], false);
        assert!(old.z_is_stick && old.flat_triggers);
        assert_eq!(says(&old, &[(ABS, 2, 255), (KEY, 0x139, 1), (KEY, 0x133, 1)]).len(), 3);
        assert_eq!(says(&old, &[(ABS, 5, 0)]), [Event::PadAxis { pad: 3, axis: Axis::RightY, value: -1.0 }]);
        let phone = shape(&[(0, 0, 65535), (1, 0, 65535), (2, 0, 65535), (5, 0, 65535), (9, 0, 1023), (10, 0, 1023)], false);
        assert!(phone.z_is_stick && !phone.flat_triggers);
        assert_eq!(says(&phone, &[(ABS, 10, 1023), (KEY, 0x138, 1)]), [Event::PadAxis { pad: 3, axis: Axis::LeftTrigger, value: 1.0 }]);
        // A device that makes no sense says nothing.
        assert_eq!(says(&shape(&[], false), &[(ABS, 0, 5), (ABS, 40, 5), (KEY, 999, 1), (77, 1, 1)]), []);
    }

    #[test]
    fn looks_at_the_real_devices() {
        let (mut pads, mut out) = (Pads::default(), Vec::new());
        pads.poll(&mut out);
        assert_eq!(size_of::<Raw>(), 24);
        assert!(out.len() >= pads.pads.len());
    }

    #[test]
    fn letters_and_places() {
        // The driver, who made it, its name, and whether it has a pedal for gas.
        for (driver, maker, name, has_gas, swapped) in [
            ("xpad", "045e", "Microsoft X-Box 360 pad", false, true),
            ("xpad", "2dc8", "8BitDo Ultimate", false, true),
            ("", "28de", "Microsoft X-Box 360 pad 0", false, true),
            ("microsoft", "045e", "Xbox Wireless Controller", true, true),
            ("playstation", "054c", "DualSense Wireless Controller", false, false),
            ("nintendo", "057e", "Nintendo Switch Pro Controller", false, false),
            ("hid-generic", "18d1", "Google LLC Stadia Controller", true, true),
            ("hid-generic", "0f0d", "HORIPAD", false, false),
        ] {
            assert_eq!(is_swapped(driver, maker, name, has_gas), swapped, "{name}");
        }
    }

    #[test]
    fn cheap_pads_that_only_number_their_buttons() {
        let all = [(0, 0, 255), (1, 0, 255), (2, 0, 255), (3, 0, 255), (5, 0, 255), (16, -1, 1), (17, -1, 1)];
        let mut s = shape(&all, false);
        (s.numbered, s.flat_triggers) = (Some(false), true);
        let press = |button| Event::PadButton { pad: 3, button, down: true };
        let axis = |axis, value| Event::PadAxis { pad: 3, axis, value };
        assert_eq!(says(&s, &[(KEY, 0x122, 1), (KEY, 0x120, 1), (KEY, 0x129, 1)]), [press(Button::South), press(Button::North), press(Button::Start)]);
        assert_eq!(says(&s, &[(KEY, 0x126, 1), (KEY, 0x127, 1)]), [axis(Axis::LeftTrigger, 1.0), axis(Axis::RightTrigger, 1.0)]);
        assert_eq!(says(&s, &[(ABS, 2, 0), (ABS, 3, 255), (ABS, 5, 0)]), [axis(Axis::RightX, 1.0), axis(Axis::RightY, -1.0)]);
        s.numbered = Some(true);
        assert_eq!(says(&s, &[(KEY, 0x120, 1), (KEY, 0x121, 1), (KEY, 0x124, 1)]), [press(Button::West), press(Button::South), press(Button::LeftShoulder)]);
    }
}
