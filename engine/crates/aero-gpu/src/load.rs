//! Finds the system's Vulkan while the program runs. Linked to it, a game wouldn't even start without a driver, and
//! couldn't tell why.
use crate::vk::{AllocationCallbacks, ExtensionProperties, InstanceCreateInfo, LayerProperties};
use crate::Result;
use std::ffi::{c_char, c_void, CStr};
use std::sync::OnceLock;

/// What the player should do. Whatever is missing, it begins with this.
pub const NEEDS: &str = "This game needs a graphics driver with Vulkan 1.3. On Ubuntu and Debian install mesa-vulkan-drivers, on Windows update the driver of your graphics card.";

/// The commands that come before there is an instance.
pub struct Loader {
    pub create_instance: extern "C" fn(*const InstanceCreateInfo, *const AllocationCallbacks, *mut *mut c_void) -> i32,
    pub get_instance_proc_addr: extern "C" fn(*mut c_void, *const c_char) -> *const c_void,
    pub enumerate_layers: extern "C" fn(*mut u32, *mut LayerProperties) -> i32,
    #[allow(dead_code)]
    pub enumerate_extensions: extern "C" fn(*const c_char, *mut u32, *mut ExtensionProperties) -> i32,
}

#[cfg(unix)]
mod system {
    use super::*;
    use std::ffi::c_int;
    pub const NAMES: [&CStr; 2] = [c"libvulkan.so.1", c"libvulkan.so"];

    unsafe extern "C" {
        fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    pub fn open(name: &CStr) -> *mut c_void {
        const NOW: c_int = 2;
        unsafe { dlopen(name.as_ptr(), NOW) }
    }

    pub fn find(library: *mut c_void, name: &CStr) -> *const c_void {
        unsafe { dlsym(library, name.as_ptr()) }
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    pub const NAMES: [&CStr; 1] = [c"vulkan-1.dll"];

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryA(name: *const c_char) -> *mut c_void;
        fn GetProcAddress(library: *mut c_void, name: *const c_char) -> *const c_void;
    }

    pub fn open(name: &CStr) -> *mut c_void {
        unsafe { LoadLibraryA(name.as_ptr()) }
    }

    pub fn find(library: *mut c_void, name: &CStr) -> *const c_void {
        unsafe { GetProcAddress(library, name.as_ptr()) }
    }
}

/// Looked for once. The library is never unloaded.
pub fn loader() -> Result<&'static Loader> {
    static LOADER: OnceLock<std::result::Result<Loader, String>> = OnceLock::new();
    LOADER.get_or_init(load).as_ref().map_err(|why| why.clone())
}

fn load() -> std::result::Result<Loader, String> {
    let lacks = |what: &CStr| format!("{NEEDS} ({} is missing.)", what.to_string_lossy());
    let library = system::NAMES.iter().map(|name| system::open(name)).find(|l| !l.is_null());
    let library = library.ok_or_else(|| lacks(system::NAMES[0]))?;
    let find = |name: &CStr| {
        let at = system::find(library, name);
        if at.is_null() { Err(lacks(name)) } else { Ok(at) }
    };
    // Sound because these are the types that Vulkan's headers give these names.
    unsafe {
        Ok(Loader {
            create_instance: std::mem::transmute::<*const c_void, extern "C" fn(*const InstanceCreateInfo, *const AllocationCallbacks, *mut *mut c_void) -> i32>(find(c"vkCreateInstance")?),
            get_instance_proc_addr: std::mem::transmute::<*const c_void, extern "C" fn(*mut c_void, *const c_char) -> *const c_void>(find(c"vkGetInstanceProcAddr")?),
            enumerate_layers: std::mem::transmute::<*const c_void, extern "C" fn(*mut u32, *mut LayerProperties) -> i32>(find(c"vkEnumerateInstanceLayerProperties")?),
            enumerate_extensions: std::mem::transmute::<*const c_void, extern "C" fn(*const c_char, *mut u32, *mut ExtensionProperties) -> i32>(find(c"vkEnumerateInstanceExtensionProperties")?),
        })
    }
}
