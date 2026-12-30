//! One effect per helper. Only a file explicitly selected by the user reaches this module.
mod clap;
mod vst3;

use super::{format_of, is_link, pe_machine};
use std::{
    ffi::c_void,
    fs::{self, File},
    io::{self, Read, Write},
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

mod editor;
#[derive(Clone, Copy, Debug, Default)]
struct Event {
    offset: u32,
    kind: u32,
    id: u32,
    value: f64,
}
struct Param {
    id: u32,
    name: String,
    value: f64,
}
trait Effect {
    fn name(&self) -> &str;
    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[Event],
    ) -> Result<(), String>;
    fn parameters(&mut self) -> Vec<Param>;
    fn editor(&mut self, parent: *mut c_void) -> Result<(u32, u32), String>;
    fn close_editor(&mut self);
    fn changes(&mut self) -> Vec<(u32, f64)> {
        Vec::new()
    }
}
fn label(out: &mut impl Write, text: &str) -> io::Result<()> {
    let text: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
    out.write_all(&(text.len() as u32).to_le_bytes())?;
    out.write_all(text.as_bytes())
}
fn hello(tag: &[u8; 4], text: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    let text: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
    out.write_all(tag)?;
    out.write_all(&(text.len() as u32).to_le_bytes())?;
    out.write_all(text.as_bytes())?;
    out.flush()
}

pub(super) fn serve(path: &Path, instrument: bool) -> io::Result<()> {
    // Don't leave a Windows fault dialog on screen if the module crashes.
    unsafe {
        SetErrorMode(0x0001 | 0x0002 | 0x8000);
    }
    let _apartment = editor::Apartment::init();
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
            match load(&lib, 48_000, LIMIT, instrument) {
                Ok(effect) => effect,
                Err(msg) => return hello(b"FAIL", &msg),
            }
        }
        None => return hello(b"FAIL", "Fichier VST3 ou CLAP attendu."),
    };
    let mut out = io::BufWriter::new(io::stdout());
    out.write_all(b"FM03")?;
    label(&mut out, effect.name())?;
    let mut params = effect.parameters();
    params.retain(|p| p.value.is_finite());
    params.truncate(256);
    out.write_all(&(params.len() as u32).to_le_bytes())?;
    for p in params {
        out.write_all(&p.id.to_le_bytes())?;
        out.write_all(&p.value.clamp(0., 1.).to_le_bytes())?;
        label(&mut out, &p.name)?;
    }
    out.flush()?;
    let mut view = editor::Editor::default();
    let result = process_stream(&mut *effect, &mut view, &mut out);
    view.close(&mut *effect);
    drop(effect);
    drop(lib);
    result
}
fn process_stream(
    effect: &mut dyn Effect,
    view: &mut editor::Editor,
    output: &mut impl Write,
) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut buffer = [0u8; 4 + LIMIT * 8];
    let mut l = [0f32; LIMIT];
    let mut r = [0f32; LIMIT];
    let mut events = Vec::with_capacity(640);
    loop {
        view.pump(effect);
        if input.read(&mut buffer[..1])? == 0 {
            return Ok(());
        }
        input.read_exact(&mut buffer[1..4])?;
        let n = u32::from_le_bytes(buffer[..4].try_into().unwrap()) as usize;
        if n == 0 {
            // Editor control packets are serialized between audio blocks.
            let mut action = [0u8];
            input.read_exact(&mut action)?;
            let result = match action[0] {
                1 | 2 => view.show(effect, action[0] == 2),
                3 => {
                    view.close(effect);
                    Ok(())
                }
                _ => Ok(()),
            };
            label(output, result.err().as_deref().unwrap_or(""))?;
            send_changes(effect, output)?;
            output.flush()?;
            continue;
        }
        if n > LIMIT {
            return Err(super::invalid("Trop de trames."));
        }
        let mut count = [0; 4];
        input.read_exact(&mut count)?;
        let count = u32::from_le_bytes(count);
        if count > 640 {
            return Err(super::invalid("Trop d’événements."));
        }
        events.clear();
        for _ in 0..count {
            let mut b = [0; 20];
            input.read_exact(&mut b)?;
            let num = |n: usize| u32::from_le_bytes(b[n..n + 4].try_into().unwrap());
            let e = Event {
                offset: num(0),
                kind: num(4),
                id: num(8),
                value: f64::from_le_bytes(b[12..20].try_into().unwrap()),
            };
            if e.offset >= n as u32
                || !(1..=4).contains(&e.kind)
                || !(0.0..=1.0).contains(&e.value)
                || (e.kind < 3 && e.id > 127)
            {
                return Err(super::invalid("Événement invalide."));
            }
            events.push(e);
        }
        events.sort_by_key(|e| e.offset);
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
            .process(&mut l[..n], &mut r[..n], &events)
            .map_err(io::Error::other)?;
        for (i, pair) in buffer[4..end].chunks_exact_mut(8).enumerate() {
            if !l[i].is_finite() || !r[i].is_finite() {
                return Err(super::invalid("Sortie non finie."));
            }
            pair[..4].copy_from_slice(&l[i].to_le_bytes());
            pair[4..].copy_from_slice(&r[i].to_le_bytes());
        }
        output.write_all(&buffer[..end])?;
        send_changes(effect, output)?;
        output.flush()?;
    }
}

fn send_changes(effect: &mut dyn Effect, output: &mut impl Write) -> io::Result<()> {
    let mut changes = effect.changes();
    changes.retain(|(_, v)| v.is_finite());
    changes.truncate(256);
    output.write_all(&(changes.len() as u32).to_le_bytes())?;
    for (id, value) in changes {
        output.write_all(&id.to_le_bytes())?;
        output.write_all(&value.clamp(0., 1.).to_le_bytes())?;
    }
    Ok(())
}
