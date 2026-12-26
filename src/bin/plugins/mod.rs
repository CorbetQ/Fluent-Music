//! One effect per helper. Only a file explicitly selected by the user reaches this module.
mod clap;
mod vst3;

use super::{format_of, is_link, pe_machine};
use std::{
    ffi::c_void,
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};

const LIMIT: usize = 256;

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryExW(path: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, symbol: *const u8) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
    fn SetErrorMode(mode: u32) -> u32;
}

struct Library {
    module: *mut c_void,
    path: PathBuf,
}

impl Library {
    fn open(path: &Path) -> Result<Self, String> {
        if path.to_string_lossy().starts_with(['\\', '/']) || !path.is_absolute() {
            return Err("Choisir un fichier local avec lettre de lecteur.".into());
        }
        let info = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if !info.is_file() || is_link(&info) {
            return Err("Choisir le fichier du plugin dans Contents\\x86_64-win.".into());
        }
        let arch = File::open(path)
            .and_then(pe_machine)
            .map_err(|e| e.to_string())?;
        if arch != 0x8664 {
            return Err(
                "Ce module ne contient pas une DLL x64. Choisir la version Windows x64.".into(),
            );
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32
        let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), 0x900) };
        if module.is_null() {
            return Err(format!(
                "Chargement du module impossible. {}",
                io::Error::last_os_error()
            ));
        }
        Ok(Self {
            module,
            path: path.into(),
        })
    }

    fn path(&self) -> &Path {
        &self.path
    }

    unsafe fn symbol(&self, name: &'static [u8]) -> Result<*mut c_void, String> {
        assert_eq!(name.last(), Some(&0));
        let ptr = GetProcAddress(self.module, name.as_ptr());
        if ptr.is_null() {
            return Err(format!(
                "Point d’entrée {} introuvable.",
                String::from_utf8_lossy(&name[..name.len() - 1])
            ));
        }
        Ok(ptr)
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.module);
        }
    }
}

trait Effect {
    fn name(&self) -> &str;
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> Result<(), String>;
}

fn hello(tag: &[u8; 4], text: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    let text: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
    out.write_all(tag)?;
    out.write_all(&(text.len() as u32).to_le_bytes())?;
    out.write_all(text.as_bytes())?;
    out.flush()
}

pub(super) fn serve(path: &Path) -> io::Result<()> {
    // Don't leave a Windows fault dialog on screen if the module crashes.
    unsafe {
        SetErrorMode(0x0001 | 0x0002 | 0x8000);
    }
    let lib;
    let mut effect = match format_of(path) {
        Some(fmt) => {
            lib = match Library::open(path) {
                Ok(lib) => lib,
                Err(msg) => return hello(b"FAIL", &msg),
            };
            let load = if fmt == "CLAP" {
                clap::load
            } else {
                vst3::load
            };
            match load(&lib, 48_000, LIMIT) {
                Ok(effect) => effect,
                Err(msg) => return hello(b"FAIL", &msg),
            }
        }
        None => return hello(b"FAIL", "Fichier VST3 ou CLAP attendu."),
    };
    hello(b"FMFX", effect.name())?;
    // The effect must be stopped and destroyed before unloading its library.
    let result = process_stream(&mut *effect);
    drop(effect);
    drop(lib);
    result
}

fn process_stream(effect: &mut dyn Effect) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut buffer = [0u8; 4 + LIMIT * 8];
    let mut l = [0f32; LIMIT];
    let mut r = [0f32; LIMIT];
    loop {
        if input.read(&mut buffer[..1])? == 0 {
            return Ok(());
        }
        input.read_exact(&mut buffer[1..4])?;
        let n = u32::from_le_bytes(buffer[..4].try_into().unwrap()) as usize;
        if !(1..=LIMIT).contains(&n) {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "Nombre de trames incorrect.",
            ));
        }
        let end = 4 + n * 8;
        input.read_exact(&mut buffer[4..end])?;
        for (i, pair) in buffer[4..end].chunks_exact(8).enumerate() {
            l[i] = f32::from_le_bytes(pair[..4].try_into().unwrap());
            r[i] = f32::from_le_bytes(pair[4..].try_into().unwrap());
            if !l[i].is_finite() || !r[i].is_finite() {
                return Err(super::invalid("Entrée non finie."));
            }
        }
        effect
            .process(&mut l[..n], &mut r[..n])
            .map_err(io::Error::other)?;
        for (i, pair) in buffer[4..end].chunks_exact_mut(8).enumerate() {
            if !l[i].is_finite() || !r[i].is_finite() {
                return Err(super::invalid("Sortie non finie."));
            }
            pair[..4].copy_from_slice(&l[i].to_le_bytes());
            pair[4..].copy_from_slice(&r[i].to_le_bytes());
        }
        output.write_all(&buffer[..end])?;
        output.flush()?;
    }
}
