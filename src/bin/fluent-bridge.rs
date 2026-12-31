//! Isolated Windows x64 effects host. Only --effect loads a selected DLL.
//! All wire values are little-endian. Request = u32 frames, f32 gain, LR pairs.
//! Reply = u32 frames, LR pairs. A clean EOF between packets ends the session.

use std::env;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::ExitCode;

#[cfg(all(windows, target_arch = "x86_64"))]
mod codec;
#[cfg(all(windows, target_arch = "x86_64"))]
mod plugins;

const MAX_FRAMES: usize = 4096;
const FRAME_BYTES: usize = 2 * std::mem::size_of::<f32>();
const USAGE: &str = "fluent-bridge --self-test | --audio | --inspect CHEMIN | --effect CHEMIN | --instrument CHEMIN";

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}

fn audio(mut input: impl Read, mut output: impl Write) -> io::Result<()> {
    // Reuse the reply packet for both input and output. Never allocate using
    // an untrusted frame count, or send an incomplete block to the caller.
    let mut packet = [0u8; 4 + MAX_FRAMES * FRAME_BYTES];
    let mut gain_bytes = [0u8; 4];
    loop {
        match input.read(&mut packet[..1]) {
            Ok(0) => return Ok(()),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
            Ok(_) => {}
        }
        input.read_exact(&mut packet[1..4])?;
        let frames = u32::from_le_bytes(packet[..4].try_into().unwrap()) as usize;
        if !(1..=MAX_FRAMES).contains(&frames) {
            return Err(invalid("Bloc audio hors limites (1 à 4096 trames)."));
        }
        input.read_exact(&mut gain_bytes)?;
        let gain = f32::from_le_bytes(gain_bytes);
        if !(0.0..=2.0).contains(&gain) {
            return Err(invalid("Gain hors limites (0 à 2)."));
        }
        let end = 4 + frames * FRAME_BYTES;
        input.read_exact(&mut packet[4..end])?;
        for bytes in packet[4..end].chunks_exact_mut(4) {
            let sample = f32::from_le_bytes(bytes[..].try_into().unwrap());
            if !sample.is_finite() {
                return Err(invalid("Échantillon non fini."));
            }
            bytes.copy_from_slice(&(sample * gain).clamp(-1.0, 1.0).to_le_bytes());
        }
        output.write_all(&packet[..end])?;
        output.flush()?;
    }
}

fn self_test() -> io::Result<()> {
    let mut request = 2_u32.to_le_bytes().to_vec();
    for value in [2.0_f32, 0.25, -0.375, 0.75, -1.0] {
        request.extend_from_slice(&value.to_le_bytes());
    }
    let mut expected = 2_u32.to_le_bytes().to_vec();
    for value in [0.5_f32, -0.75, 1.0, -1.0] {
        expected.extend_from_slice(&value.to_le_bytes());
    }
    let mut response = Vec::new();
    audio(request.as_slice(), &mut response)?;
    if response != expected {
        return Err(invalid("Échec du test de gain stéréo."));
    }
    Ok(())
}

// Inspect only the DOS header, the PE/COFF header and the optional-header
// magic. The machine field alone cannot distinguish every Arm64EC/Arm64X
// image. A plausible DLL header does not prove that plugin exports exist.
fn pe_machine(mut file: impl Read + Seek) -> io::Result<u16> {
    let size = file.seek(SeekFrom::End(0))?;
    file.seek(SeekFrom::Start(0))?;
    let mut dos = [0u8; 64];
    file.read_exact(&mut dos)?;
    if &dos[..2] != b"MZ" {
        return Err(invalid("Signature DOS absente."));
    }
    let offset = u64::from(u32::from_le_bytes(dos[60..64].try_into().unwrap()));
    if offset < 64 || offset + 26 > size {
        return Err(invalid("Position de l’en-tête PE incorrecte."));
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut header = [0u8; 26];
    file.read_exact(&mut header)?;
    if &header[..4] != b"PE\0\0" {
        return Err(invalid("Signature PE absente."));
    }
    let word = |i: usize| u16::from_le_bytes([header[i], header[i + 1]]);
    let machine = word(4);
    let optional = u64::from(word(20));
    if word(22) & 0x2000 == 0 || optional < 2 || offset + 24 + optional > size {
        return Err(invalid(
            "En-tête de bibliothèque Windows incomplet ou invalide.",
        ));
    }
    match (machine, word(24)) {
        (0x014c, 0x10b) | (0x8664 | 0xaa64, 0x20b) => Ok(machine),
        (0x014c | 0x8664 | 0xaa64, _) => Err(invalid("Type PE incompatible avec la machine.")),
        (_, 0x10b | 0x20b) => Ok(machine),
        _ => Err(invalid("Type PE inconnu.")),
    }
}

fn format_of(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?;
    ["VST3", "CLAP"]
        .into_iter()
        .find(|f| ext.eq_ignore_ascii_case(f))
}

fn print_info(path: &Path, format: &str) -> io::Result<()> {
    let machine = pe_machine(File::open(path)?)?;
    let architecture = match machine {
        0x8664 => "x64",
        0xaa64 => "ARM64",
        0x014c => "x86",
        _ => "inconnue",
    };
    writeln!(
        io::stdout().lock(),
        "{format}\t{architecture}\t0x{machine:04X}\t{}",
        path.display()
    )
}

fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // A junction is a reparse point even when it is not a symlink.
        if meta.is_dir() && meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

fn inspect(path: &Path) -> io::Result<()> {
    let format = format_of(path).ok_or_else(|| invalid("Fichier .vst3 ou .clap attendu."))?;
    #[cfg(windows)]
    if path.to_string_lossy().starts_with(['\\', '/']) {
        return Err(invalid(
            "Indiquez un chemin local relatif ou avec lettre de lecteur.",
        ));
    }
    let meta = fs::symlink_metadata(path)?;
    if is_link(&meta) {
        return Err(invalid("Les liens ne sont pas suivis."));
    }
    if meta.is_file() {
        return print_info(path, format);
    }
    if !meta.is_dir() {
        return Err(invalid("Ce chemin ne désigne ni un fichier ni un dossier."));
    }

    // Restrict inspection to Contents/<architecture>-win/*.vst3 (or *.clap)
    // inside the explicitly selected bundle. Ignore resources and helpers.
    let contents = path.join("Contents");
    let meta = fs::symlink_metadata(&contents)?;
    if is_link(&meta) || !meta.is_dir() {
        return Err(invalid("Dossier Contents invalide."));
    }
    let mut found = false;
    for (i, arch) in fs::read_dir(contents)?.enumerate() {
        if i >= 64 {
            return Err(invalid("Trop de dossiers dans le paquet."));
        }
        let arch = arch?;
        if !arch
            .file_name()
            .to_string_lossy()
            .to_ascii_lowercase()
            .ends_with("-win")
        {
            continue;
        }
        let meta = fs::symlink_metadata(arch.path())?;
        if !meta.is_dir() || is_link(&meta) {
            continue;
        }
        for (j, entry) in fs::read_dir(arch.path())?.enumerate() {
            if j >= 256 {
                return Err(invalid("Trop de fichiers dans le dossier du module."));
            }
            let file = entry?.path();
            if format_of(&file) == Some(format) {
                let meta = fs::symlink_metadata(&file)?;
                if meta.is_file() && !is_link(&meta) {
                    print_info(&file, format)?;
                    found = true;
                }
            }
        }
    }
    if !found {
        return Err(invalid("Aucun module Windows dans Contents/*-win."));
    }
    Ok(())
}

fn run() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let mode = args.next();
    match (
        mode.as_deref().and_then(|s| s.to_str()),
        args.next(),
        args.next(),
    ) {
        #[cfg(all(windows, target_arch = "x86_64"))]
        (Some("--decode"), Some(path), None) => codec::convert(Path::new(&path), None),
        #[cfg(all(windows, target_arch = "x86_64"))]
        (Some("--transcode"), Some(src), Some(dest)) => {
            codec::convert(Path::new(&src), Some(Path::new(&dest)))
        }
        (Some("--audio"), None, None) => audio(io::stdin().lock(), io::stdout().lock()),
        (Some("--inspect"), Some(path), None) => inspect(Path::new(&path)),
        #[cfg(all(windows, target_arch = "x86_64"))]
        (Some("--effect"), Some(path), None) => plugins::serve(Path::new(&path), false),
        #[cfg(all(windows, target_arch = "x86_64"))]
        (Some("--instrument"), Some(path), None) => plugins::serve(Path::new(&path), true),
        (Some("--self-test"), None, None) => {
            self_test()?;
            writeln!(io::stdout().lock(), "OK {} stereo f32", env::consts::ARCH)
        }
        _ => Err(invalid(USAGE)),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("fluent-bridge: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn request(gain: f32, left: f32, right: f32) -> Vec<u8> {
        let mut bytes = 1u32.to_le_bytes().to_vec();
        for value in [gain, left, right] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn stereo_gain_and_consecutive_packets() {
        self_test().unwrap();
        let mut input = request(0.5, 1.0, -1.0);
        input.extend(request(0.0, 0.25, 0.75));
        let mut out = Vec::new();
        audio(input.as_slice(), &mut out).unwrap();
        assert_eq!(out.len(), 24);
        assert_eq!(&out[4..8], &0.5f32.to_le_bytes());
        assert_eq!(&out[8..12], &(-0.5f32).to_le_bytes());
        assert_eq!(&out[12..16], &1u32.to_le_bytes());
        assert_eq!(&out[16..], &[0; 8]);
    }

    #[test]
    fn rejects_invalid_and_incomplete_frames() {
        for bytes in [
            0u32.to_le_bytes().to_vec(),
            4097u32.to_le_bytes().to_vec(),
            request(f32::NAN, 1.0, 0.0),
            request(2.01, 1.0, 0.0),
            request(1.0, 0.0, f32::INFINITY),
            request(1.0, 1.0, 1.0)[..15].to_vec(),
            vec![1, 0],
        ] {
            let mut out = Vec::new();
            assert!(audio(bytes.as_slice(), &mut out).is_err());
            assert!(out.is_empty());
        }
    }

    #[test]
    fn distinguishes_pe_machine_and_rejects_bad_offsets() {
        let mut bytes = [0u8; 512];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60] = 128;
        bytes[128..132].copy_from_slice(b"PE\0\0");
        bytes[148] = 240;
        bytes[151] = 0x20;
        for (machine, magic) in [(0xaa64u16, 0x20bu16), (0x8664, 0x20b), (0x014c, 0x10b)] {
            bytes[132..134].copy_from_slice(&machine.to_le_bytes());
            bytes[152..154].copy_from_slice(&magic.to_le_bytes());
            assert_eq!(pe_machine(Cursor::new(&bytes)).unwrap(), machine);
        }
        bytes[151] = 0;
        assert!(pe_machine(Cursor::new(&bytes)).is_err());
        bytes[151] = 0x20;
        bytes[63] = 255;
        assert!(pe_machine(Cursor::new(&bytes)).is_err());
        assert_eq!(format_of(Path::new("Effet.VsT3")), Some("VST3"));
        assert_eq!(format_of(Path::new("Effet.clap")), Some("CLAP"));
        assert_eq!(format_of(Path::new("Effet.clap.exe")), None);
    }
}
