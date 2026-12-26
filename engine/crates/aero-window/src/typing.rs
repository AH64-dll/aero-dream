//! What a key types, after the keyboard's layout and dead keys. The desktop's own library knows the layouts.
use crate::system::{c_text, functions, Library};
use std::ffi::{c_char, c_int, c_void};
use std::ptr::null_mut;

functions! { Xkb {
    xkb_context_new(c_int) -> *mut c_void;
    xkb_keymap_new_from_string(*mut c_void, *const c_char, c_int, c_int) -> *mut c_void;
    xkb_keymap_unref(*mut c_void);
    xkb_state_new(*mut c_void) -> *mut c_void;
    xkb_state_unref(*mut c_void);
    xkb_state_update_mask(*mut c_void, u32, u32, u32, u32, u32, u32) -> c_int;
    xkb_state_key_get_one_sym(*mut c_void, u32) -> u32;
    xkb_state_key_get_utf8(*mut c_void, u32, *mut u8, usize) -> c_int;
    xkb_compose_table_new_from_locale(*mut c_void, *const c_char, c_int) -> *mut c_void;
    xkb_compose_state_new(*mut c_void, c_int) -> *mut c_void;
    xkb_compose_state_feed(*mut c_void, u32) -> c_int;
    xkb_compose_state_get_status(*mut c_void) -> c_int;
    xkb_compose_state_get_utf8(*mut c_void, *mut u8, usize) -> c_int;
} }

const COMPOSING: c_int = 1;
const COMPOSED: c_int = 2;
const CANCELLED: c_int = 3;

pub struct Typing {
    xkb: Xkb,
    context: *mut c_void,
    state: *mut c_void,
    /// Null where the language has no dead keys.
    compose: *mut c_void,
}

impl Typing {
    pub fn new() -> Result<Typing, String> {
        let xkb = Xkb::load(&Library::open("libxkbcommon.so.0")?)?;
        let context = (xkb.xkb_context_new)(0);
        if context.is_null() {
            return Err("no keyboard layouts".into());
        }
        let set = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let language = set("LC_ALL").or_else(|| set("LC_CTYPE")).or_else(|| set("LANG")).unwrap_or_else(|| "C".into());
        let table = (xkb.xkb_compose_table_new_from_locale)(context, c_text(&language)?.as_ptr(), 0);
        let compose = if table.is_null() { null_mut() } else { (xkb.xkb_compose_state_new)(table, 0) };
        Ok(Typing { xkb, context, state: null_mut(), compose })
    }

    /// The layout, as text of the desktop's.
    pub fn learn(&mut self, map: &[u8]) {
        let Ok(map) = c_text(&String::from_utf8_lossy(map)) else { return };
        let map = (self.xkb.xkb_keymap_new_from_string)(self.context, map.as_ptr(), 1, 0);
        if map.is_null() {
            return;
        }
        let state = (self.xkb.xkb_state_new)(map);
        // The state keeps the map.
        (self.xkb.xkb_keymap_unref)(map);
        if !state.is_null() {
            let old = std::mem::replace(&mut self.state, state);
            if !old.is_null() {
                (self.xkb.xkb_state_unref)(old);
            }
        }
    }

    pub fn hold(&mut self, down: u32, latched: u32, locked: u32, layout: u32) {
        if !self.state.is_null() {
            (self.xkb.xkb_state_update_mask)(self.state, down, latched, locked, 0, 0, layout);
        }
    }

    /// `code` as in Linux' input events. Nothing for keys that write nothing.
    pub fn press(&mut self, code: u32) -> Option<String> {
        if self.state.is_null() {
            return None;
        }
        let mut bytes = [0u8; 64];
        let mut length = 0;
        let mut status = 0;
        if !self.compose.is_null() {
            (self.xkb.xkb_compose_state_feed)(self.compose, (self.xkb.xkb_state_key_get_one_sym)(self.state, code + 8));
            status = (self.xkb.xkb_compose_state_get_status)(self.compose);
        }
        match status {
            COMPOSING | CANCELLED => {}
            COMPOSED => length = (self.xkb.xkb_compose_state_get_utf8)(self.compose, bytes.as_mut_ptr(), bytes.len()),
            _ => length = (self.xkb.xkb_state_key_get_utf8)(self.state, code + 8, bytes.as_mut_ptr(), bytes.len()),
        }
        let typed = String::from_utf8_lossy(bytes.get(..length.max(0) as usize)?).to_string();
        // Enter, Tab and what Ctrl makes of letters.
        (!typed.is_empty() && !typed.chars().any(|c| c.is_control())).then_some(typed)
    }
}
