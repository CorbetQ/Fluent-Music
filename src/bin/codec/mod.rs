//! libsndfile lives only in this short-lived x64 process. Load the packaged
//! library by absolute name, never from a clip or the document directory.
use super::invalid;
use std::{
    ffi::c_void,
    io::{self, Write},
    os::windows::ffi::OsStrExt,
    path::Path,
};
type Handle = *mut c_void;
#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
    fn GetProcAddress(module: Handle, symbol: *const u8) -> Handle;
    fn FreeLibrary(module: Handle) -> i32;
}
struct Library(Handle);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
#[repr(C)]
#[derive(Default)]
struct Info {
    frames: i64,
    rate: i32,
    channels: i32,
    format: i32,
    sections: i32,
    seekable: i32,
}
type Close = unsafe extern "C" fn(Handle) -> i32;
struct Sound(Handle, Close);
impl Sound {
    fn finish(&mut self) -> io::Result<()> {
        if !self.0.is_null()
            && unsafe { (self.1)(std::mem::replace(&mut self.0, std::ptr::null_mut())) } != 0
        {
            return Err(invalid("Erreur à la fermeture du fichier audio."));
        }
        Ok(())
    }
}
impl Drop for Sound {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}
fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}
pub fn convert(source: &Path, target: Option<&Path>) -> io::Result<()> {
    let dll = std::env::current_exe()?.with_file_name("sndfile.dll");
    // SAFETY: signatures mirror sndfile.h 1.2.2. Handles are closed before
    // unloading the module. Each read/write is limited by the stereo buffer.
    unsafe {
        let lib = Library(LoadLibraryExW(
            wide(&dll).as_ptr(),
            std::ptr::null_mut(),
            0x900,
        ));
        if lib.0.is_null() {
            return Err(invalid("sndfile.dll introuvable ou incompatible."));
        }
        macro_rules! symbol {
            ($sym:literal,$t:ty) => {{
                let addr = GetProcAddress(lib.0, concat!($sym, "\0").as_ptr());
                if addr.is_null() {
                    return Err(invalid("Bibliothèque de codecs incomplète."));
                }
                std::mem::transmute::<Handle, $t>(addr)
            }};
        }
        let open = symbol!(
            "sf_wchar_open",
            unsafe extern "C" fn(*const u16, i32, *mut Info) -> Handle
        );
        let close = symbol!("sf_close", Close);
        let read = symbol!(
            "sf_readf_float",
            unsafe extern "C" fn(Handle, *mut f32, i64) -> i64
        );
        let write = symbol!(
            "sf_writef_float",
            unsafe extern "C" fn(Handle, *const f32, i64) -> i64
        );
        let error = symbol!("sf_error", unsafe extern "C" fn(Handle) -> i32);
        let command = symbol!(
            "sf_command",
            unsafe extern "C" fn(Handle, i32, Handle, i32) -> i32
        );
        let mut info = Info::default();
        let input = Sound(open(wide(source).as_ptr(), 0x10, &mut info), close);
        if input.0.is_null() {
            return Err(invalid("Fichier audio non reconnu ou illisible."));
        }
        if !(1..=2).contains(&info.channels)
            || !(8000..=192000).contains(&info.rate)
            || info.frames > i64::from(info.rate) * 600
        {
            return Err(invalid(
                "Audio accepté en mono ou stéréo, 8 à 192 kHz, jusqu’à 10 minutes.",
            ));
        }
        let mut out = io::BufWriter::new(io::stdout().lock());
        let mut dest = if let Some(path) = target {
            let format = match path.extension().and_then(|s| s.to_str()) {
                Some("aiff") => 0x020002,
                Some("flac") => 0x170002,
                Some("ogg") => 0x200060,
                Some("mp3") => 0x230082,
                _ => return Err(invalid("Format de sortie inconnu.")),
            };
            if info.channels != 2 || info.rate != 48000 || path.exists() {
                return Err(invalid("Sortie indisponible."));
            }
            let mut params = Info {
                rate: 48000,
                channels: 2,
                format,
                ..Default::default()
            };
            let file = Sound(open(wide(path).as_ptr(), 0x20, &mut params), close);
            if file.0.is_null() {
                return Err(invalid("Impossible d’ouvrir l’encodeur."));
            }
            if matches!(format, 0x200060 | 0x230082) {
                let mut quality = 0.75f64;
                command(file.0, 0x1300, (&mut quality as *mut f64).cast(), 8);
            }
            Some(file)
        } else {
            out.write_all(&info.rate.to_le_bytes())?;
            out.write_all(&info.channels.to_le_bytes())?;
            None
        };
        let mut buf = [0f32; 8192];
        let mut total = 0;
        loop {
            let frames = read(input.0, buf.as_mut_ptr(), 4096);
            if !(0..=4096).contains(&frames) || error(input.0) != 0 {
                return Err(invalid("Lecture audio interrompue."));
            }
            if frames == 0 {
                break;
            }
            total += frames;
            if total > i64::from(info.rate) * 600 {
                return Err(invalid("Audio trop long."));
            }
            if let Some(file) = &dest {
                if write(file.0, buf.as_ptr(), frames) != frames || error(file.0) != 0 {
                    return Err(invalid("Échec de l’encodage."));
                }
            } else {
                for x in &buf[..(frames as usize * info.channels as usize)] {
                    if !(-16.0..=16.0).contains(x) {
                        return Err(invalid("Échantillon non valide."));
                    }
                    out.write_all(&x.to_le_bytes())?;
                }
            }
        }
        if total == 0 {
            return Err(invalid("Fichier audio vide."));
        }
        if let Some(file) = &mut dest {
            file.finish()?;
        }
        out.flush()
    }
}
