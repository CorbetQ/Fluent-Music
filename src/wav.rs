//! Export stéréo PCM 16 bits. Le rendu utilise le même moteur que la lecture.
use crate::engine::{Engine, PreparedSoundFont};
use crate::model::Project;
use std::io::{self, Seek, SeekFrom, Write};
use std::sync::Arc;

const RATE: u32 = 48_000;
const FRAME_BYTES: usize = 4;
const BLOCK: usize = 2048;
pub const MAX_TAIL: usize = RATE as usize * 80;
const FADE: usize = RATE as usize / 50;
const QUIET: usize = RATE as usize * 5 / 4;

fn header(data_bytes: u32) -> Vec<u8> {
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes()); // taille du bloc fmt
    h.extend_from_slice(&1u16.to_le_bytes()); // PCM
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&RATE.to_le_bytes());
    h.extend_from_slice(&(RATE * FRAME_BYTES as u32).to_le_bytes());
    h.extend_from_slice(&(FRAME_BYTES as u16).to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data_bytes.to_le_bytes());
    h
}

fn write_stream<W: Write + Seek>(
    target: &mut W,
    engine: &mut Engine,
    frames: usize,
) -> io::Result<()> {
    let start = target.stream_position()?;
    target.write_all(&header(0))?;
    let mut stereo = [0.0; BLOCK * 2];
    let mut pcm = [0; BLOCK * FRAME_BYTES];
    let mut at = 0;
    let mut silent = 0;
    let limit = frames + MAX_TAIL;

    while at < limit && silent < QUIET {
        // Aligner un bloc sur la fin du morceau pour préserver tous les
        // silences voulus. Seul le silence après cette frontière est élagué.
        let tail = at >= frames;
        let n = BLOCK.min(if tail { limit - at } else { frames - at });
        engine.render(&mut stereo[..2 * n]);
        if let Some(error) = engine.router.error.take() {
            return Err(io::Error::other(error));
        }
        let mut used = if tail { 0 } else { n };
        for i in 0..n {
            // Fondu de sécurité sur les 20 dernières ms d'une banque SF2
            // dont le son ne s'éteindrait pas dans les 80 secondes.
            let gain = (limit - at - i - 1).min(FADE) as f32 / FADE as f32;
            for ch in 0..2 {
                let sample = (stereo[2 * i + ch] * gain * 32768.0).round() as i16;
                let offset = i * FRAME_BYTES + 2 * ch;
                pcm[offset..offset + 2].copy_from_slice(&sample.to_le_bytes());
                if tail && sample != 0 {
                    used = i + 1;
                }
            }
        }
        if used != 0 {
            // Conserver les pauses internes si le son reprend.
            while silent != 0 {
                let gap = BLOCK.min(silent);
                target.write_all(&[0; BLOCK * FRAME_BYTES][..gap * FRAME_BYTES])?;
                silent -= gap;
            }
            target.write_all(&pcm[..used * FRAME_BYTES])?;
        }
        silent += n - used;
        at += n;
    }

    let data_bytes = ((at - silent) * FRAME_BYTES) as u32;
    target.seek(SeekFrom::Start(start))?;
    target.write_all(&header(data_bytes))?;
    target.seek(SeekFrom::Current(i64::from(data_bytes)))?;
    target.flush()
}

/// La cible est un nouveau fichier ou un tampon vide, fourni par l'application.
pub fn render<W: Write + Seek>(
    target: &mut W,
    project: Arc<Project>,
    font: Option<PreparedSoundFont>,
) -> Result<(), String> {
    render_routed(target, project, font, vec![])
}

pub fn render_routed<W: Write + Seek>(
    target: &mut W,
    project: Arc<Project>,
    font: Option<PreparedSoundFont>,
    list: Vec<(crate::model::Slot, std::path::PathBuf)>,
) -> Result<(), String> {
    let mut engine = prepare(project, font, list)?;
    let frames = engine.arrangement_frames() as usize;
    write_stream(target, &mut engine, frames)
        .map_err(|e| format!("Échec de l’écriture du fichier WAV. {e}"))
}
pub fn stems(
    dir: &std::path::Path,
    project: Arc<Project>,
    font: Option<PreparedSoundFont>,
    list: Vec<(crate::model::Slot, std::path::PathBuf)>,
) -> Result<(), String> {
    let mut engine = prepare(
        project.clone(),
        font,
        list.into_iter().filter(|(s, _)| s.bus != 0).collect(),
    )?;
    let frames = engine.arrangement_frames() as usize;
    *engine.router.stems() =
        Some(crate::stems::Writer::new(dir, &project, frames).map_err(|e| e.to_string())?);
    let mut stereo = [0.; BLOCK * 2];
    let mut remaining = frames + MAX_TAIL;
    while remaining > 0 {
        let n = remaining.min(BLOCK);
        engine.render(&mut stereo[..n * 2]);
        let router = &mut engine.router;
        if let Some(e) = router.error.take() {
            return Err(e);
        }
        if router.stems().as_ref().unwrap().silent() >= QUIET {
            break;
        }
        remaining -= n;
    }
    engine
        .router
        .stems()
        .take()
        .unwrap()
        .finish()
        .map_err(|e| e.to_string())
}
fn prepare(
    project: Arc<Project>,
    font: Option<PreparedSoundFont>,
    list: Vec<(crate::model::Slot, std::path::PathBuf)>,
) -> Result<Engine, String> {
    project.validate()?;
    let solo = project.tracks.iter().any(|t| t.solo);
    if font.is_none()
        && project.tracks.iter().any(|t| {
            t.instrument == "sf2"
                && !list
                    .iter()
                    .any(|(s, _)| s.instrument && s.bus == t.uid && s.wet() == 1.)
                && !t.mute
                && (!solo || t.solo)
                && !t.notes.is_empty()
        })
    {
        return Err("Chargez la banque SF2 avant d’exporter les pistes qui l’utilisent.".into());
    }
    let mut engine = Engine::new(RATE);
    if !list.is_empty() {
        engine.router = crate::graph::Router::offline(list)?;
    }
    engine.set_project(project);
    if engine.set_soundfont(font).is_some() {
        return Err("La banque SF2 doit être préparée à 48 kHz pour l’export audio.".into());
    }
    engine.set_looping(false);
    engine.set_playing(true);
    let frames = engine.arrangement_frames();
    // 64 mesures à 30 BPM en 4/4. Le RIFF reste largement sous les 4 Gio.
    if frames == 0 || frames > 512 * u64::from(RATE) {
        return Err("La durée du projet dépasse la limite de l’export audio.".into());
    }
    Ok(engine)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Note, Track};
    use std::io::Cursor;

    fn project(instrument: &str, mute: bool) -> Arc<Project> {
        Arc::new(Project {
            mix: Default::default(),
            mastering: Default::default(),
            bpm: 300.0,
            bars: 1,
            master: 1.0,
            tracks: vec![Track {
                audio: Default::default(),
                uid: 0,
                name: "Essai".into(),
                instrument: instrument.into(),
                volume: 1.0,
                pan: -1.0,
                mute,
                solo: false,
                notes: vec![Note {
                    step: 15,
                    length: 1,
                    pitch: 60,
                    velocity: 127,
                }],
            }],
        })
    }

    #[test]
    fn silent_bar_has_exact_pcm_header_and_no_extra_tail() {
        let mut out = Cursor::new(Vec::new());
        render(&mut out, project("keys", true), None).unwrap();
        let bytes = out.get_ref();
        assert_eq!(out.position(), bytes.len() as u64);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[4..8], &(bytes.len() as u32 - 8).to_le_bytes());
        assert_eq!(&bytes[8..16], b"WAVEfmt ");
        assert_eq!(&bytes[16..24], &[16, 0, 0, 0, 1, 0, 2, 0]);
        assert_eq!(&bytes[24..28], &48_000u32.to_le_bytes());
        assert_eq!(&bytes[28..32], &192_000u32.to_le_bytes());
        assert_eq!(&bytes[32..36], &[4, 0, 16, 0]);
        assert_eq!(&bytes[36..40], b"data");
        assert_eq!(&bytes[40..44], &153_600u32.to_le_bytes());
        assert_eq!(bytes.len(), 44 + 38_400 * 4);
        assert!(bytes[44..].iter().all(|&b| b == 0));
    }

    #[test]
    fn preserves_release_on_left_without_restarting_arrangement() {
        let mut out = Cursor::new(Vec::new());
        render(&mut out, project("keys", false), None).unwrap();
        let bytes = out.into_inner();
        let audio = &bytes[44..];
        assert_eq!(&bytes[40..44], &(audio.len() as u32).to_le_bytes());
        assert!(audio[..36_000 * 4].iter().all(|&b| b == 0));
        assert!(audio[38_400 * 4..].iter().any(|&b| b != 0));
        assert!(audio.len() < (38_400 + 48_000) * 4);
        assert!(audio.chunks_exact(4).all(|frame| frame[2..] == [0, 0]));
    }

    #[test]
    fn write_failure_is_reported() {
        let mut storage = [0; 100];
        let mut out = Cursor::new(&mut storage[..]);
        let err = render(&mut out, project("keys", false), None).unwrap_err();
        assert!(err.contains("écriture"));
    }

    #[test]
    fn missing_bank_fails_before_writing() {
        let mut out = Cursor::new(Vec::new());
        let err = render(&mut out, project("sf2", false), None).unwrap_err();
        assert!(err.contains("SF2"));
        assert!(out.get_ref().is_empty());
        render(&mut out, project("sf2", true), None).unwrap();
    }
}
