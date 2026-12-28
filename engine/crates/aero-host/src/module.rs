use crate::library::Library;
use crate::Result;
use aero_script::abi::{Call, VERSION};
use aero_world::{Schema, World};
use std::ffi::c_void;

type Run = unsafe extern "C" fn(*const Call);
type Size = extern "C" fn(u32) -> usize;
type Copy = unsafe extern "C" fn(u32, *mut u8, usize);

/// The code of a script: which components it needs, and its systems.
#[derive(Clone)]
pub struct Module {
    pub name: String,
    /// Where it was loaded from. Linked code has none.
    #[cfg_attr(unix, allow(dead_code))] // Windows gives it to the program that tries new code.
    pub(crate) path: Option<String>,
    pub(crate) schemas: Vec<Schema>,
    pub(crate) systems: Vec<String>,
    pub(crate) run: Run,
}

/// More than any real module has. A wrong file mustn't make us allocate without end.
const MOST_BYTES: usize = 16 << 20;

impl Module {
    /// Code that is part of this program. Give it `describe()`, `SYSTEMS` and `run` of a crate with `script!`.
    pub fn linked(name: &str, description: &[u8], systems: &str, run: Run) -> Result<Self> {
        let schemas = World::load_schemas(description)?;
        let systems = systems.split_whitespace().map(str::to_string).collect();
        Ok(Self { name: name.into(), path: None, schemas, systems, run })
    }

    /// A shared object, made with the crate's feature `module`. Each build must have a new path.
    pub fn open(name: &str, path: &str) -> Result<Self> {
        let library = Library::open(path)?;
        // Sound because `script!` makes these with exactly these types, and the version is checked first.
        let size: Size = unsafe { std::mem::transmute(library.find("aero_module_size")?) };
        let version = size(0);
        if version != VERSION as usize {
            return Err(format!("{name} was built for script version {version}, but the engine has {VERSION}"));
        }
        let copy: Copy = unsafe { std::mem::transmute(library.find("aero_module_copy")?) };
        let run: Run = unsafe { std::mem::transmute::<*mut c_void, Run>(library.find("aero_module_run")?) };
        let part = |what: u32| -> Result<Vec<u8>> {
            let length = size(what);
            if length > MOST_BYTES {
                return Err(format!("{name} describes itself with {length} bytes"));
            }
            let mut bytes = vec![0u8; length];
            unsafe { copy(what, bytes.as_mut_ptr(), length) };
            Ok(bytes)
        };
        let systems = String::from_utf8(part(2)?).map_err(|_| format!("{name} has broken system names"))?;
        Ok(Self { path: Some(path.into()), ..Self::linked(name, &part(1)?, &systems, run)? })
    }

    pub fn systems(&self) -> &[String] {
        &self.systems
    }
    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.schemas.iter().map(|s| s.name.as_str())
    }
}
