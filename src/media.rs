//! File conversion happens outside both the render callback and the GUI.
//! The child has a time limit and supplies only bounded interleaved PCM.
use crate::{
    engine::PreparedSoundFont,
    files,
    mastering::Mastering,
    model::{AudioClip, Project, Slot, MAX_AUDIO_FRAMES},
    wav,
};
use std::{
    io::{BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
const RATE: usize = 48000;
static NEXT: AtomicU64 = AtomicU64::new(1);
fn unique() -> String {
    format!(
        "{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
fn bridge(src: &Path, dest: Option<&Path>) -> Result<Vec<f32>, String> {
    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("fluent-bridge.exe");
    #[cfg(test)]
    let exe = std::env::var_os("FLUENT_TEST_BRIDGE")
        .map(PathBuf::from)
        .unwrap_or(exe);
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    if let Some(path) = dest {
        cmd.arg("--transcode").arg(src).arg(path);
    } else {
        cmd.arg("--decode").arg(src);
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Passerelle audio indisponible. {e}"))?;
    let pipe = child.stdout.take().unwrap();
    let reader = dest
        .is_none()
        .then(|| std::thread::spawn(move || decode(BufReader::new(pipe))));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() < Duration::from_secs(180) => {
                std::thread::sleep(Duration::from_millis(10))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Conversion interrompue ou délai dépassé.".into());
            }
        }
    };
    if !status.success() {
        let mut err = String::new();
        let _ = child
            .stderr
            .take()
            .unwrap()
            .take(4096)
            .read_to_string(&mut err);
        return Err(if err.is_empty() {
            "Le décodeur audio s’est arrêté.".into()
        } else {
            err.trim().to_owned()
        });
    }
    match reader {
        Some(r) => r.join().map_err(|_| "Lecture audio interrompue.")?,
        None => Ok(Vec::new()),
    }
}
// 32-tap windowed sinc with a low-pass cutoff for downsampling. Only the
// current source window is kept, even for long 192 kHz recordings.
fn decode(mut input: impl Read) -> Result<Vec<f32>, String> {
    let mut word = [0; 4];
    let truncated = |_: std::io::Error| "Flux audio incomplet.".to_string();
    input.read_exact(&mut word).map_err(truncated)?;
    let rate = u32::from_le_bytes(word) as usize;
    input.read_exact(&mut word).map_err(truncated)?;
    let channels = u32::from_le_bytes(word) as usize;
    if !(8000..=192000).contains(&rate) || !(1..=2).contains(&channels) {
        return Err("Format audio invalide.".into());
    }
    let mut count = 0usize;
    let mut pcm = Vec::new();
    let mut window = [[0f32; 2]; 32];
    let mut eof = false;
    let mut read_pair = || -> Result<Option<[f32; 2]>, String> {
        let mut pair = [0.; 2];
        if input.read(&mut word[..1]).map_err(truncated)? == 0 {
            return Ok(None);
        }
        input.read_exact(&mut word[1..]).map_err(truncated)?;
        pair[0] = f32::from_le_bytes(word);
        pair[1] = if channels == 1 {
            pair[0]
        } else {
            input.read_exact(&mut word).map_err(truncated)?;
            f32::from_le_bytes(word)
        };
        if !pair.iter().all(|x| (-16.0..=16.0).contains(x)) {
            return Err("Données audio non valides.".into());
        }
        Ok(Some(pair))
    };
    if rate == RATE {
        while let Some(pair) = read_pair()? {
            if pcm.len() >= MAX_AUDIO_FRAMES * 2 {
                return Err("Clip trop long.".into());
            }
            pcm.extend(pair);
        }
    } else {
        let cutoff = (RATE as f64 / rate as f64).min(1.) * 0.96;
        let mut phases = Vec::with_capacity(1024);
        for phase in 0..1024 {
            let mut weights = [0f32; 32];
            for (k, w) in weights.iter_mut().enumerate() {
                let x = k as f64 - 15. - phase as f64 / 1024.;
                let a = std::f64::consts::PI * x;
                let v = if x == 0. {
                    cutoff
                } else {
                    (a * cutoff).sin() / a
                };
                *w = (v * (0.5 + 0.5 * (a / 16.).cos())) as f32;
            }
            let sum = weights.iter().sum::<f32>();
            for w in &mut weights {
                *w /= sum;
            }
            phases.push(weights);
        }
        for frame in 0..=MAX_AUDIO_FRAMES {
            let base = frame * rate / RATE;
            while count <= base + 16 && !eof {
                if let Some(sample) = read_pair()? {
                    window[count % 32] = sample;
                    count += 1;
                } else {
                    eof = true;
                }
            }
            if base >= count {
                break;
            }
            if frame == MAX_AUDIO_FRAMES {
                return Err("Clip trop long.".into());
            }
            let mut pair = [0.; 2];
            let weights = &phases[frame * rate % RATE * 1024 / RATE];
            for (k, w) in weights.iter().enumerate() {
                if let Some(i) = (base + k).checked_sub(15).filter(|&i| i < count) {
                    for ch in 0..2 {
                        pair[ch] += window[i % 32][ch] * w;
                    }
                }
            }
            pcm.extend(pair.map(|x| x.clamp(-16., 16.)));
        }
    }
    if pcm.is_empty() {
        return Err("Clip vide.".into());
    }
    Ok(pcm)
}
pub fn import(path: &Path) -> Result<(String, AudioClip), String> {
    let pcm = bridge(path, None)?;
    let frames = pcm.len() / 2;
    let peaks = pcm
        .chunks(frames.div_ceil(1024) * 2)
        .map(|slice| slice.iter().fold(0f32, |peak, x| peak.max(x.abs())).min(1.))
        .collect();
    let name = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    Ok((
        name,
        AudioClip {
            frames: frames as u32,
            media: unique(),
            pcm: Arc::new(pcm),
            offset: 0,
            peaks,
        },
    ))
}
struct Staging(PathBuf);
impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
pub fn export(
    path: &Path,
    format: &str,
    project: Arc<Project>,
    font: Option<PreparedSoundFont>,
    effects: Vec<(Slot, PathBuf)>,
) -> Result<String, String> {
    if !matches!(format, "wav" | "aiff" | "flac" | "mp3" | "ogg" | "stems") {
        return Err("Format inconnu.".into());
    }
    let io = |e: std::io::Error| e.to_string();
    let dir = path.with_file_name(format!(".fluent-{}", unique()));
    std::fs::create_dir(&dir).map_err(io)?;
    let stage = Staging(dir);
    if format == "stems" {
        let name = format!(
            "{} - Pistes",
            path.file_stem().unwrap_or_default().to_string_lossy()
        );
        let folder = path.with_file_name(&name);
        if folder.exists() {
            return Err(format!(
                "Le dossier « {name} » existe déjà. Choisis un autre nom."
            ));
        }
        let temp = stage.0.join("stems");
        std::fs::create_dir(&temp).map_err(io)?;
        let n = project.tracks.len() + 2;
        wav::stems(&temp, project, font, effects)?;
        std::fs::rename(temp, folder).map_err(io)?;
        return Ok(format!("{n} WAV stéréo alignés dans « {name} »."));
    }
    let raw = stage.0.join("mix.wav");
    files::write(&raw, |w| {
        if effects.is_empty() {
            wav::render(w, project, font)
        } else {
            wav::render_routed(w, project, font, effects)
        }
    })?;
    let final_file = if format == "wav" {
        raw
    } else {
        let encoded = stage.0.join(format!("mix.{format}"));
        bridge(&raw, Some(&encoded))?;
        std::fs::OpenOptions::new()
            .write(true)
            .open(&encoded)
            .map_err(io)?
            .sync_all()
            .map_err(io)?;
        encoded
    };
    // Meter the actual decoded deliverable, including lossy overshoot. An error
    // at any stage leaves an existing destination intact.
    let mut data = bridge(&final_file, None)?;
    let mut meter = Mastering::new();
    meter.process(&Default::default(), &mut data);
    let [_, level, peak] = meter.readings();
    std::fs::rename(&final_file, path).map_err(io)?;
    Ok(format!(
        "{} · {:.1} LUFS-I · {:.1} dBTP après décodage",
        path.file_name().unwrap_or_default().to_string_lossy(),
        level,
        peak
    ))
}
#[cfg(test)]
mod tests;
