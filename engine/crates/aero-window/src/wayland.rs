//! A window on a Wayland desktop. The desktop's own C library carries the messages, because Vulkan drivers want
//! its connection, too. Everything above that is here.
use crate::protocols;
use crate::system::{c_text, functions, is_ready, take_shared, text, Library};
use crate::typing::Typing;
use crate::{Event, Key};
use std::ffi::{c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

type Proxy = *mut c_void;

/// `struct wl_message`.
#[repr(C)]
struct Message {
    name: *const c_char,
    signs: *const c_char,
    types: *const *const Interface,
}

/// `struct wl_interface`.
#[repr(C)]
struct Interface {
    name: *const c_char,
    version: c_int,
    request_count: c_int,
    requests: *const Message,
    event_count: c_int,
    events: *const Message,
}

/// `struct wl_array`.
#[repr(C)]
struct Array {
    size: usize,
    room: usize,
    data: *const u32,
}

type Dispatch = extern "C" fn(*const c_void, Proxy, u32, *const Message, *const u64) -> c_int;

functions! { Client {
    wl_display_connect(*const c_char) -> Proxy;
    wl_display_disconnect(Proxy);
    wl_display_get_fd(Proxy) -> c_int;
    wl_display_get_error(Proxy) -> c_int;
    wl_display_flush(Proxy) -> c_int;
    wl_display_roundtrip(Proxy) -> c_int;
    wl_display_prepare_read(Proxy) -> c_int;
    wl_display_read_events(Proxy) -> c_int;
    wl_display_cancel_read(Proxy);
    wl_display_dispatch_pending(Proxy) -> c_int;
    wl_proxy_marshal_array_flags(Proxy, u32, *const Interface, u32, u32, *mut u64) -> Proxy;
    wl_proxy_add_dispatcher(Proxy, Dispatch, *const c_void, *mut c_void) -> c_int;
    wl_proxy_get_version(Proxy) -> u32;
    wl_proxy_destroy(Proxy);
} }

const DESTROY: u32 = 1;

/// All messages that aren't in the C library, in its form. They live as long as the program.
struct Protocols {
    core: Library,
    all: Vec<*mut Interface>,
}

/// Stays for ever, as the library wants it.
fn kept<T>(list: Vec<T>) -> *const T {
    let at = list.as_ptr();
    std::mem::forget(list);
    at
}

impl Protocols {
    fn new(core: Library) -> Protocols {
        let word = |t: &str| c_text(t).unwrap_or_default().into_raw() as *const c_char;
        let all: Vec<*mut Interface> = protocols::ALL
            .iter()
            .map(|p| {
                Box::into_raw(Box::new(Interface { name: word(p.name), version: p.version, request_count: 0, requests: null(), event_count: 0, events: null() }))
            })
            .collect();
        let it = Protocols { core, all };
        for (p, at) in protocols::ALL.iter().zip(&it.all) {
            let messages = |from: &[protocols::Message]| -> *const Message {
                let list: Vec<Message> = from
                    .iter()
                    .map(|(name, signs, types)| {
                        let types: Vec<*const Interface> = types.split(',').map(|t| it.named(t)).collect();
                        Message { name: word(name), signs: word(signs), types: kept(types) }
                    })
                    .collect();
                kept(list)
            };
            // Nobody else has seen it yet.
            let one = unsafe { &mut **at };
            (one.request_count, one.requests) = (p.requests.len() as c_int, messages(p.requests));
            (one.event_count, one.events) = (p.events.len() as c_int, messages(p.events));
        }
        it
    }

    /// Null for what we never make, such as pop-up windows.
    fn named(&self, name: &str) -> *const Interface {
        match protocols::ALL.iter().position(|p| p.name == name) {
            Some(i) => self.all[i],
            None if name.starts_with("wl_") => self.core.find(&format!("{name}_interface")).map_or(null(), |at| at as *const Interface),
            None => null(),
        }
    }
}

/// What a message comes from.
#[derive(Clone, Copy, PartialEq)]
enum From {
    Registry,
    Shell,
    Surface,
    Frame,
    Top,
    Seat,
    Pointer,
    Keyboard,
    Relative,
    Scale,
    Screen,
    Beat,
}

struct State {
    c: Client,
    protocols: Protocols,
    display: Proxy,
    /// The desktop has their addresses.
    ears: Vec<Box<Ear>>,
    registry: Proxy,
    compositor: Proxy,
    shell: Proxy,
    seat: Proxy,
    viewporter: Proxy,
    decorator: Proxy,
    relatives: Proxy,
    constraints: Proxy,
    scales: Proxy,
    shapes: Proxy,
    idlers: Proxy,
    pixels: Proxy,
    surface: Proxy,
    frame: Proxy,
    top: Proxy,
    viewport: Proxy,
    pointer: Proxy,
    keyboard: Proxy,
    relative: Proxy,
    locked: Proxy,
    shape: Proxy,
    /// Keeps the screen on while it is there.
    awake: Proxy,
    /// The screens, with how many thousandths of a picture each shows in a second.
    screens: Vec<(Proxy, u32)>,
    /// Those that the window is on.
    on: Vec<Proxy>,
    /// Hears when the desktop has shown a picture and is ready for the next one.
    beat: Option<Box<Ear>>,
    /// Since when that is waited for.
    due: Option<Instant>,
    /// The number of the seat among all that the desktop offers.
    seat_name: u32,
    events: Vec<Event>,
    /// In points.
    size: [u32; 2],
    /// What the desktop asked for last. 0 means as we like.
    asked: [i32; 2],
    /// Its size before it was full screen.
    own: [u32; 2],
    /// Pixels for a point, times 120.
    scale: u32,
    is_open: bool,
    is_closed: bool,
    is_full: bool,
    is_suspended: bool,
    is_captured: bool,
    is_typing: bool,
    typing: Option<Typing>,
    mouse: [f32; 2],
    /// The last time the pointer came in, which the desktop wants to hear for changing its looks.
    entered: u32,
    wheel: [Wheel; 2],
    /// The key that repeats, and when next.
    repeats: Option<(u32, Instant)>,
    /// Between two repeats and before the first.
    pace: (Duration, Duration),
}

/// One notch comes in up to three ways, from old to new.
#[derive(Default)]
struct Wheel {
    points: f32,
    notches: f32,
    parts: f32,
}

fn fixed(word: u64) -> f32 {
    word as u32 as i32 as f32 / 256.0
}

fn from_pointer(at: *const c_void) -> u64 {
    at as usize as u64
}

impl State {
    /// Sends a request. `makes` is the interface of the object that it creates.
    fn send(&self, to: Proxy, request: u32, makes: Option<&str>, arguments: &[u64], flags: u32) -> Proxy {
        if to.is_null() {
            return null_mut();
        }
        let mut words = [0u64; 8];
        words[..arguments.len()].copy_from_slice(arguments);
        let interface = makes.map_or(null(), |m| self.protocols.named(m));
        let version = (self.c.wl_proxy_get_version)(to);
        (self.c.wl_proxy_marshal_array_flags)(to, request, interface, version, flags, words.as_mut_ptr())
    }

    fn call(&self, to: Proxy, request: u32, arguments: &[u64]) {
        self.send(to, request, None, arguments, 0);
    }

    fn listen(&mut self, to: Proxy, from: From) {
        if !to.is_null() {
            let ear = Box::new(Ear { from, state: self });
            (self.c.wl_proxy_add_dispatcher)(to, dispatch, &*ear as *const Ear as *const c_void, null_mut());
            self.ears.push(ear);
        }
    }

    fn bind(&mut self, name: u32, interface: &str, offered: u32, most: u32) -> Proxy {
        let at = self.protocols.named(interface);
        if at.is_null() {
            return null_mut();
        }
        let known = unsafe { (*at).version } as u32;
        let version = offered.min(most).min(known);
        let mut words = [name as u64, from_pointer(unsafe { (*at).name } as *const c_void), version as u64, 0];
        (self.c.wl_proxy_marshal_array_flags)(self.registry, 0, at, version, 0, words.as_mut_ptr())
    }

    /// Destroys an object whose request for that has this number.
    fn end(&self, what: &mut Proxy, request: u32) {
        let old = std::mem::replace(what, null_mut());
        self.send(old, request, None, &[], DESTROY);
    }

    fn heard(&mut self, from: From, event: u32, a: &[u64; 6], object: Proxy) {
        match (from, event) {
            (From::Registry, 0) => self.offered(a[0] as u32, &unsafe { text(a[1] as usize as *const c_char) }, a[2] as u32),
            (From::Registry, 1) if a[0] as u32 == self.seat_name => self.hands(0),
            // Whoever doesn't answer seems to hang.
            (From::Shell, 0) => self.call(object, 3, &[a[0]]),
            (From::Frame, 0) => {
                self.call(object, 4, &[a[0]]);
                self.is_open = true;
                self.settle();
            }
            (From::Top, 0) => {
                self.asked = [a[0] as u32 as i32, a[1] as u32 as i32];
                let states = a[2] as usize as *const Array;
                let has = |what: u32| {
                    let all = unsafe { states.as_ref() };
                    all.is_some_and(|all| (0..all.size / 4).any(|i| unsafe { *all.data.add(i) } == what))
                };
                (self.is_full, self.is_suspended) = (has(2), has(9));
            }
            (From::Top, 1) => {
                self.is_closed = true;
                self.events.push(Event::Close);
            }
            (From::Surface, 0) => self.on.push(a[0] as usize as Proxy),
            (From::Surface, 1) => self.on.retain(|on| *on != a[0] as usize as Proxy),
            (From::Screen, 1) if a[0] & 1 != 0 => {
                if let Some(screen) = self.screens.iter_mut().find(|s| s.0 == object) {
                    screen.1 = a[3] as u32;
                }
            }
            (From::Beat, 0) => {
                self.due = None;
                (self.c.wl_proxy_destroy)(object);
            }
            // Only for desktops that know no parts of points.
            (From::Surface, 2) if self.scales.is_null() => self.scaled(a[0] as u32 * 120),
            (From::Scale, 0) => self.scaled(a[0] as u32),
            (From::Seat, 0) => self.hands(a[0] as u32),
            (From::Pointer, _) => self.pointed(event, a),
            (From::Keyboard, _) => self.typed(event, a),
            (From::Relative, 0) if self.is_captured => {
                // As the hand moved, before the desktop makes quick movements longer.
                let [x, y] = self.mouse;
                self.events.push(Event::Mouse { x, y, dx: fixed(a[4]), dy: fixed(a[5]) });
            }
            _ => {}
        }
    }

    fn offered(&mut self, name: u32, interface: &str, version: u32) {
        match interface {
            "wl_compositor" => self.compositor = self.bind(name, interface, version, 6),
            "xdg_wm_base" => {
                self.shell = self.bind(name, interface, version, 6);
                self.listen(self.shell, From::Shell);
            }
            "wl_seat" if self.seat.is_null() => {
                self.seat = self.bind(name, interface, version, 8);
                self.seat_name = name;
                self.listen(self.seat, From::Seat);
            }
            "wl_output" => {
                let screen = self.bind(name, interface, version, 1);
                self.listen(screen, From::Screen);
                self.screens.push((screen, 0));
            }
            "wp_viewporter" => self.viewporter = self.bind(name, interface, version, 1),
            "zxdg_decoration_manager_v1" => self.decorator = self.bind(name, interface, version, 1),
            "zwp_relative_pointer_manager_v1" => self.relatives = self.bind(name, interface, version, 1),
            "zwp_pointer_constraints_v1" => self.constraints = self.bind(name, interface, version, 1),
            "wp_fractional_scale_manager_v1" => self.scales = self.bind(name, interface, version, 1),
            "wp_cursor_shape_manager_v1" => self.shapes = self.bind(name, interface, version, 1),
            "wp_single_pixel_buffer_manager_v1" => self.pixels = self.bind(name, interface, version, 1),
            "zwp_idle_inhibit_manager_v1" => self.idlers = self.bind(name, interface, version, 1),
            _ => {}
        }
    }

    /// Mouse and keyboard come and go. Bit 0 is a mouse, bit 1 a keyboard.
    fn hands(&mut self, has: u32) {
        if has & 1 != 0 && self.pointer.is_null() {
            self.pointer = self.send(self.seat, 0, Some("wl_pointer"), &[0], 0);
            self.listen(self.pointer, From::Pointer);
            self.relative = self.send(self.relatives, 1, Some("zwp_relative_pointer_v1"), &[0, from_pointer(self.pointer)], 0);
            self.listen(self.relative, From::Relative);
            self.shape = self.send(self.shapes, 1, Some("wp_cursor_shape_device_v1"), &[0, from_pointer(self.pointer)], 0);
        } else if has & 1 == 0 && !self.pointer.is_null() {
            self.unlock();
            let (mut shape, mut relative, mut pointer) = (self.shape, self.relative, self.pointer);
            self.end(&mut shape, 0);
            self.end(&mut relative, 0);
            self.end(&mut pointer, 1);
            (self.shape, self.relative, self.pointer) = (shape, relative, pointer);
        }
        if has & 2 != 0 && self.keyboard.is_null() {
            self.keyboard = self.send(self.seat, 1, Some("wl_keyboard"), &[0], 0);
            self.listen(self.keyboard, From::Keyboard);
        } else if has & 2 == 0 && !self.keyboard.is_null() {
            let mut keyboard = self.keyboard;
            self.end(&mut keyboard, 0);
            self.keyboard = keyboard;
            self.repeats = None;
            self.events.push(Event::Focus(false));
        }
    }

    fn pointed(&mut self, event: u32, a: &[u64; 6]) {
        match event {
            // In, with the place.
            0 => {
                self.entered = a[0] as u32;
                self.mouse = [fixed(a[2]), fixed(a[3])];
                self.dress();
                if self.is_captured {
                    self.lock();
                }
            }
            2 => {
                let [x, y] = [fixed(a[1]), fixed(a[2])];
                let [from_x, from_y] = std::mem::replace(&mut self.mouse, [x, y]);
                if !self.is_captured || self.relative.is_null() {
                    self.events.push(Event::Mouse { x, y, dx: x - from_x, dy: y - from_y });
                }
            }
            3 => {
                let button = match a[2] as u32 {
                    0x110 => 0,
                    0x111 => 2,
                    0x112 => 1,
                    0x113 => 3,
                    0x114 => 4,
                    _ => return,
                };
                let [x, y] = self.mouse;
                self.events.push(Event::MouseButton { button, down: a[3] as u32 == 1, x, y });
            }
            4 => self.wheel[(a[1] & 1) as usize].points += fixed(a[2]),
            8 => self.wheel[(a[0] & 1) as usize].notches += a[1] as u32 as i32 as f32,
            9 => self.wheel[(a[0] & 1) as usize].parts += a[1] as u32 as i32 as f32 / 120.0,
            // What belongs together is over.
            5 => self.roll(),
            _ => {}
        }
        // Old desktops never say that.
        if event == 4 && (self.c.wl_proxy_get_version)(self.pointer) < 5 {
            self.roll();
        }
    }

    fn roll(&mut self) {
        // About ten points for a notch.
        let [down, right] = std::mem::take(&mut self.wheel)
            .map(|w| if w.parts != 0.0 { w.parts } else if w.notches != 0.0 { w.notches } else { w.points / 10.0 });
        if down != 0.0 || right != 0.0 {
            self.events.push(Event::Wheel { x: right, y: -down });
        }
    }

    fn typed(&mut self, event: u32, a: &[u64; 6]) {
        match event {
            0 => {
                let map = take_shared(a[1] as u32 as c_int, a[2] as u32 as usize);
                if let (Some(typing), Some(map), 1) = (&mut self.typing, map, a[0] as u32) {
                    typing.learn(&map);
                }
            }
            1 => self.events.push(Event::Focus(true)),
            2 => {
                self.repeats = None;
                self.events.push(Event::Focus(false));
            }
            3 => {
                let (code, down) = (a[2] as u32, a[3] as u32 == 1);
                let key = Key::from_linux(code);
                if let Some(key) = key {
                    self.events.push(Event::Key { key, down, repeat: false });
                }
                if !down {
                    self.repeats = self.repeats.filter(|r| r.0 != code);
                } else if !key.is_some_and(Key::is_modifier) {
                    self.repeats = (self.pace.0 > Duration::ZERO).then(|| (code, Instant::now() + self.pace.1));
                    self.write(code);
                }
            }
            4 => {
                if let Some(typing) = &mut self.typing {
                    typing.hold(a[1] as u32, a[2] as u32, a[3] as u32, a[4] as u32);
                }
            }
            5 => {
                let (rate, wait) = (a[0] as u32 as i32, a[1] as u32 as i32);
                let each = if rate > 0 { Duration::from_secs(1) / rate as u32 } else { Duration::ZERO };
                self.pace = (each, Duration::from_millis(wait.max(0) as u64));
            }
            _ => {}
        }
    }

    fn write(&mut self, code: u32) {
        // Else a name could begin with a dead key from the game.
        if self.is_typing {
            self.events.extend(self.typing.as_mut().and_then(|t| t.press(code)).map(Event::Text));
        }
    }

    fn repeat(&mut self) {
        let now = Instant::now();
        // After a long picture only what fits into it, and not a hundred letters.
        for _ in 0..8 {
            let Some((code, when)) = self.repeats.filter(|r| r.1 <= now) else { return };
            self.repeats = Some((code, when + self.pace.0));
            if let Some(key) = Key::from_linux(code) {
                self.events.push(Event::Key { key, down: true, repeat: true });
            }
            self.write(code);
        }
        self.repeats = self.repeats.map(|r| (r.0, now + self.pace.0));
    }

    /// Takes the size that the desktop gave, or keeps its own.
    fn settle(&mut self) {
        let size = if self.asked[0] > 0 && self.asked[1] > 0 { self.asked.map(|n| n as u32) } else { self.own };
        if !self.is_full {
            self.own = size;
        }
        if size != self.size {
            self.size = size;
            self.events.push(Event::Resized);
        }
        // The picture has more pixels than the window has points, or fewer while it follows a new size.
        self.call(self.viewport, 2, &[self.size[0] as u64, self.size[1] as u64]);
    }

    fn scaled(&mut self, scale: u32) {
        if !self.viewport.is_null() && (60..=1200).contains(&scale) && scale != self.scale {
            self.scale = scale;
            self.events.push(Event::Resized);
        }
    }

    /// Shows the window at once, black, long before the first picture is there. Later pictures take the place of this.
    fn blacken(&self) {
        if self.pixels.is_null() || self.viewport.is_null() {
            return;
        }
        let dark = 0x0606_0606;
        let pixel = self.send(self.pixels, 1, Some("wl_buffer"), &[0, dark, dark, dark, u32::MAX as u64], 0);
        self.call(self.surface, 1, &[from_pointer(pixel), 0, 0]);
        self.call(self.surface, 9, &[0, 0, 1, 1]);
        self.call(self.surface, 6, &[]);
    }

    /// How the pointer looks: an arrow, or nothing while the mouse belongs to the game.
    fn dress(&self) {
        if self.is_captured {
            self.call(self.pointer, 0, &[self.entered as u64, 0, 0, 0]);
        } else {
            self.call(self.shape, 1, &[self.entered as u64, 1]);
        }
    }

    fn lock(&mut self) {
        if self.locked.is_null() && !self.pointer.is_null() {
            const LASTING: u64 = 2;
            let what = [0, from_pointer(self.surface), from_pointer(self.pointer), 0, LASTING];
            self.locked = self.send(self.constraints, 1, Some("zwp_locked_pointer_v1"), &what, 0);
        }
    }

    fn unlock(&mut self) {
        let mut locked = self.locked;
        self.end(&mut locked, 0);
        self.locked = locked;
    }
}

/// Who listens to an object.
struct Ear {
    from: From,
    state: *mut State,
}

/// Everything that the desktop says comes here.
extern "C" fn dispatch(ear: *const c_void, object: Proxy, event: u32, message: *const Message, arguments: *const u64) -> c_int {
    // Sound because `listen` gave this pointer, and messages are only handed out while `Desktop::hear` runs, which
    // holds no reference to the state.
    unsafe {
        let ear = &*(ear as *const Ear);
        let signs = text((*message).signs);
        let count = signs.bytes().filter(|c| c.is_ascii_lowercase()).count().min(6);
        let mut words = [0u64; 6];
        for (i, word) in words.iter_mut().enumerate().take(count) {
            *word = *arguments.add(i);
        }
        (*ear.state).heard(ear.from, event, &words, object);
    }
    0
}

pub struct Desktop {
    /// Its address stays the same as long as the desktop knows it.
    state: *mut State,
}

#[repr(C)]
struct SurfaceInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    display: Proxy,
    surface: Proxy,
}

impl Desktop {
    /// `bare`: also where the desktop draws no frame with a title around windows.
    pub fn open(title: &str, size: [u32; 2], bare: bool) -> Result<Desktop, String> {
        let library = Library::open("libwayland-client.so.0")?;
        let c = Client::load(&library)?;
        let display = (c.wl_display_connect)(null());
        if display.is_null() {
            return Err("this isn't a Wayland desktop".into());
        }
        let no = null_mut();
        let state = Box::into_raw(Box::new(State {
            c, protocols: Protocols::new(library), display, ears: Vec::new(),
            registry: no, compositor: no, shell: no, seat: no, viewporter: no, decorator: no, relatives: no, constraints: no,
            scales: no, shapes: no, idlers: no, pixels: no, surface: no, frame: no, top: no, viewport: no, pointer: no, keyboard: no,
            relative: no, locked: no, shape: no, awake: no,
            screens: Vec::new(), on: Vec::new(), beat: None, due: None,
            seat_name: 0, events: Vec::new(), size, asked: [0; 2], own: size, scale: 120,
            is_open: false, is_closed: false, is_full: false, is_suspended: false, is_captured: false, is_typing: false,
            typing: Typing::new().ok(), mouse: [0.0; 2], entered: 0, wheel: Default::default(), repeats: None,
            pace: (Duration::from_millis(40), Duration::from_millis(400)),
        }));
        // From here on dropping it cleans up.
        let desktop = Desktop { state };
        unsafe {
            (*state).registry = (*state).send(display, 1, Some("wl_registry"), &[0], 0);
            let registry = (*state).registry;
            (*state).listen(registry, From::Registry);
        }
        // First what there is, then what each of them says.
        desktop.wait()?;
        desktop.wait()?;
        unsafe { (*state).build(title, bare)? };
        for _ in 0..50 {
            desktop.wait()?;
            if unsafe { (*state).is_open } {
                unsafe { (*state).blacken() };
                desktop.wait()?;
                return Ok(desktop);
            }
        }
        Err("the desktop never showed the window".into())
    }

    /// Until everything that was sent has been answered.
    fn wait(&self) -> Result<(), String> {
        let (c, display) = unsafe { ((*self.state).c, (*self.state).display) };
        if (c.wl_display_roundtrip)(display) < 0 { Err("the desktop ended the connection".into()) } else { Ok(()) }
    }

    /// Takes what the desktop said, and waits up to `ms` milliseconds until it says something.
    fn hear(&mut self, ms: c_int) {
        let (c, display) = unsafe { ((*self.state).c, (*self.state).display) };
        while (c.wl_display_prepare_read)(display) != 0 {
            if (c.wl_display_dispatch_pending)(display) < 0 {
                break;
            }
        }
        (c.wl_display_flush)(display);
        if is_ready((c.wl_display_get_fd)(display), ms) {
            (c.wl_display_read_events)(display);
        } else {
            (c.wl_display_cancel_read)(display);
        }
        (c.wl_display_dispatch_pending)(display);
        let state = self.state();
        if (c.wl_display_get_error)(display) != 0 && !state.is_closed {
            state.is_closed = true;
            state.events.push(Event::Close);
        }
    }

    fn state(&mut self) -> &mut State {
        unsafe { &mut *self.state }
    }

    fn look(&self) -> &State {
        unsafe { &*self.state }
    }

    pub fn poll(&mut self, events: &mut Vec<Event>) {
        if !self.look().is_closed {
            self.hear(0);
            self.state().repeat();
        }
        events.append(&mut self.state().events);
    }

    /// Asks the desktop to say when it has shown the next picture that goes to it, and is ready for another one.
    pub fn ask_beat(&mut self) -> bool {
        let address = self.state;
        let state = self.state();
        if state.due.is_none() {
            let beat = state.send(state.surface, 3, Some("wl_callback"), &[0], 0);
            if beat.is_null() {
                return false;
            }
            let ear = &**state.beat.get_or_insert_with(|| Box::new(Ear { from: From::Beat, state: address })) as *const Ear;
            (state.c.wl_proxy_add_dispatcher)(beat, dispatch, ear as *const c_void, null_mut());
            state.due = Some(Instant::now());
        }
        true
    }

    /// Until then, but not longer than to this moment.
    pub fn rest(&mut self, end: Instant) {
        while self.look().due.is_some() && !self.look().is_closed {
            let left = end.saturating_duration_since(Instant::now());
            // The system counts whole milliseconds here, which is much for a screen that shows 144 pictures.
            if left < Duration::from_millis(1) {
                std::thread::sleep(left);
                return self.hear(0);
            }
            self.hear(left.as_millis() as c_int);
        }
    }

    /// Pictures in a second that the window's screen shows, or 0 if nobody knows.
    pub fn refresh(&self) -> f32 {
        let state = self.look();
        let on = state.screens.iter().filter(|s| state.on.is_empty() || state.on.contains(&s.0));
        on.map(|s| s.1).max().unwrap_or(0) as f32 / 1000.0
    }

    pub fn surface(&self, instance: *mut c_void) -> Result<u64, String> {
        type Create = extern "C" fn(*mut c_void, *const SurfaceInfo, *const c_void, *mut u64) -> c_int;
        let at = Library::open("libvulkan.so.1")?.find("vkCreateWaylandSurfaceKHR")?;
        let create = unsafe { std::mem::transmute::<*mut c_void, Create>(at) };
        let state = self.look();
        let info = SurfaceInfo { kind: 1_000_006_000, next: null(), flags: 0, display: state.display, surface: state.surface };
        let mut surface = 0;
        match create(instance, &info, null(), &mut surface) {
            0 => Ok(surface),
            code => Err(format!("connecting Vulkan to the window: error {code}")),
        }
    }

    pub fn points(&self) -> [u32; 2] {
        self.look().size
    }

    pub fn pixels(&self) -> [u32; 2] {
        let state = self.look();
        state.size.map(|n| (n * state.scale + 60) / 120)
    }

    /// Whether anybody can see it. Behind others or on another screen of work, drawing would only wait.
    pub fn is_seen(&self) -> bool {
        !self.look().is_suspended
    }

    pub fn set_title(&mut self, title: &str) {
        let state = self.state();
        if let Ok(title) = c_text(title) {
            state.call(state.top, 2, &[from_pointer(title.as_ptr() as *const c_void)]);
        }
    }

    pub fn set_fullscreen(&mut self, on: bool) {
        let state = self.state();
        state.call(state.top, if on { 11 } else { 12 }, &[0]);
    }

    pub fn capture_mouse(&mut self, on: bool) {
        let state = self.state();
        if state.is_captured == on {
            return;
        }
        state.is_captured = on;
        state.dress();
        if on {
            state.lock();
            // Whoever aims with a mouse for minutes types nothing, and the screen would go dark.
            state.awake = state.send(state.idlers, 1, Some("zwp_idle_inhibitor_v1"), &[0, from_pointer(state.surface)], 0);
        } else {
            state.unlock();
            let mut awake = state.awake;
            state.end(&mut awake, 0);
            state.awake = awake;
        }
    }

    pub fn set_typing(&mut self, on: bool) {
        self.state().is_typing = on;
    }
}

impl State {
    fn build(&mut self, title: &str, bare: bool) -> Result<(), String> {
        if self.compositor.is_null() || self.shell.is_null() {
            return Err("this desktop has no windows".into());
        }
        if self.decorator.is_null() && !bare {
            return Err("this desktop draws no frames around windows".into());
        }
        self.surface = self.send(self.compositor, 0, Some("wl_surface"), &[0], 0);
        self.listen(self.surface, From::Surface);
        let surface = from_pointer(self.surface);
        self.viewport = self.send(self.viewporter, 1, Some("wp_viewport"), &[0, surface], 0);
        let scale = self.send(self.scales, 1, Some("wp_fractional_scale_v1"), &[0, surface], 0);
        self.listen(scale, From::Scale);
        self.frame = self.send(self.shell, 2, Some("xdg_surface"), &[0, surface], 0);
        self.listen(self.frame, From::Frame);
        self.top = self.send(self.frame, 1, Some("xdg_toplevel"), &[0], 0);
        self.listen(self.top, From::Top);
        if self.top.is_null() {
            return Err("the desktop made no window".into());
        }
        let name = c_text(title)?;
        self.call(self.top, 2, &[from_pointer(name.as_ptr() as *const c_void)]);
        self.call(self.top, 3, &[from_pointer(name.as_ptr() as *const c_void)]);
        self.call(self.top, 8, &[320, 200]);
        let frame = self.send(self.decorator, 1, Some("zxdg_toplevel_decoration_v1"), &[0, from_pointer(self.top)], 0);
        const BY_THE_DESKTOP: u64 = 2;
        self.call(frame, 1, &[BY_THE_DESKTOP]);
        self.call(self.surface, 6, &[]);
        Ok(())
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        unsafe {
            // The desktop forgets all our objects with the connection.
            let state = Box::from_raw(self.state);
            (state.c.wl_display_disconnect)(state.display);
        }
    }
}
