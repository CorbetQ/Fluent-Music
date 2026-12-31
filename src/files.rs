use crate::model::{Project, Session};
use rustysynth::SoundFont;
use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::sync::Arc;

pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    let f = File::open(path).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    const MAX: u64 = 16 * 1024 * 1024;
    f.take(MAX + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() > MAX as usize {
        return Err("Fichier supérieur à 16 Mio.".into());
    }
    Ok(data)
}
pub fn parse(data: &[u8]) -> Result<Session, String> {
    let mut doc: Session =
        serde_json::from_slice(data).map_err(|e| format!("Projet illisible. {e}"))?;
    if !(1..=3).contains(&doc.version) {
        return Err("Version de projet non prise en charge.".into());
    }
    // Project data never grants permission to access a path on the computer.
    if let Some(r) = &mut doc.font {
        r.file = r.file.file_name().ok_or("Référence SF2 vide.")?.into();
    }
    if let Some(fx) = &doc.effect {
        if fx.mix > 100
            || fx.name.len() > 1024
            || fx.file.len() > 1024
            || fx.file.contains(['/', '\\', ':'])
            || fx.file.is_empty()
        {
            return Err("Référence d’effet non valide.".into());
        }
    }
    doc.project.validate()?;
    crate::model::validate_slots(&doc.slots, &doc.project)?;
    Ok(doc)
}
// A portable session contains one PCM block per distinct media id in track order.
// Only read this file. No path in the JSON is ever resolved to load audio.
pub fn load(path: &Path) -> Result<Session, String> {
    let mut file = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
    let mut tag = [0; 8];
    let truncated = |_: std::io::Error| "Session audio incomplète.".to_owned();
    file.read_exact(&mut tag).map_err(truncated)?;
    if &tag != b"FLUENT03" {
        let doc = parse(&read(path)?)?;
        if doc.project.tracks.iter().any(|t| t.instrument == "audio") {
            return Err("Audio intégré absent.".into());
        }
        return Ok(doc);
    }
    let mut buf = [0; 4];
    file.read_exact(&mut buf).map_err(truncated)?;
    let n = u32::from_le_bytes(buf) as usize;
    if n > 16 * 1024 * 1024 {
        return Err("Métadonnées trop volumineuses.".into());
    }
    let mut json = vec![0; n];
    file.read_exact(&mut json).map_err(truncated)?;
    let mut doc = parse(&json)?;
    let mut clips = std::collections::HashMap::<String, Arc<Vec<f32>>>::new();
    let mut total = 0;
    for track in doc
        .project
        .tracks
        .iter_mut()
        .filter(|t| t.instrument == "audio")
    {
        let a = &mut track.audio;
        let count = a.frames as usize * 2;
        if let Some(existing) = clips.get(&a.media) {
            if existing.len() != count {
                return Err("Taille de clip incohérente.".into());
            }
            a.pcm = existing.clone();
            continue;
        }
        total += count;
        if total > crate::model::MAX_PROJECT_SAMPLES {
            return Err("Projet supérieur à 512 Mio d’audio.".into());
        }
        let mut pcm = Vec::with_capacity(count);
        for _ in 0..count {
            file.read_exact(&mut buf).map_err(truncated)?;
            let x = f32::from_le_bytes(buf);
            if !(-16.0..=16.0).contains(&x) {
                return Err("Échantillon audio invalide.".into());
            }
            pcm.push(x);
        }
        a.pcm = Arc::new(pcm);
        clips.insert(a.media.clone(), a.pcm.clone());
    }
    if file.read(&mut buf).map_err(truncated)? != 0 {
        return Err("Données de fin inattendues.".into());
    }
    Ok(doc)
}
pub fn internal_bank() -> Result<Arc<SoundFont>, String> {
    let mut data = &include_bytes!("../assets/Porcelaine.sf2")[..];
    SoundFont::new(&mut data)
        .map(Arc::new)
        .map_err(|e| e.to_string())
}
pub fn bank(path: &Path) -> Result<Arc<SoundFont>, String> {
    let f = File::open(path).map_err(|e| e.to_string())?;
    if f.metadata().map_err(|e| e.to_string())?.len() > 256 * 1024 * 1024 {
        return Err("La banque dépasse les 256 Mio acceptés par cette version.".into());
    }
    let mut src = BufReader::new(f);
    let sound = std::panic::catch_unwind(move || SoundFont::new(&mut src))
        .map_err(|_| "Structure SoundFont invalide.")?
        .map_err(|e| e.to_string())?;
    if sound.get_presets().is_empty() {
        return Err("La banque ne contient aucun son.".into());
    }
    Ok(Arc::new(sound))
}

// Always finish and sync the adjacent temporary file before replacing the old version.
pub fn write(
    path: &Path,
    action: impl FnOnce(&mut BufWriter<File>) -> Result<(), String>,
) -> Result<(), String> {
    let filename = path
        .file_name()
        .ok_or("Nom de fichier vide.")?
        .to_string_lossy();
    let tmp = path.with_file_name(format!(".{filename}.{}.tmp", std::process::id()));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    let result = (|| {
        let mut out = BufWriter::new(file);
        action(&mut out)?;
        out.flush().map_err(|e| e.to_string())?;
        out.get_ref().sync_all().map_err(|e| e.to_string())?;
        drop(out);
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}
pub fn save(
    path: &Path,
    project: &Project,
    font: Option<crate::model::FontRef>,
    slots: Vec<crate::model::Slot>,
) -> Result<(), String> {
    project.validate()?;
    crate::model::validate_slots(&slots, project)?;
    let session = Session {
        version: 3,
        project: project.clone(),
        font,
        effect: None,
        slots,
    };
    write(path, |out| {
        let data = serde_json::to_vec(&session).map_err(|e| e.to_string())?;
        if data.len() > 16 * 1024 * 1024 {
            return Err("Métadonnées supérieures à 16 Mio.".into());
        }
        if !project.tracks.iter().any(|t| t.instrument == "audio") {
            return out.write_all(&data).map_err(|e| e.to_string());
        }
        let mut saved = std::collections::HashMap::new();
        let mut total = 0;
        out.write_all(b"FLUENT03")
            .and_then(|_| out.write_all(&(data.len() as u32).to_le_bytes()))
            .and_then(|_| out.write_all(&data))
            .map_err(|e| e.to_string())?;
        for clip in project
            .tracks
            .iter()
            .filter(|t| t.instrument == "audio")
            .map(|t| &t.audio)
        {
            if clip.pcm.len() != clip.frames as usize * 2 {
                return Err("Fichier audio manquant.".into());
            }
            if let Some(n) = saved.insert(&clip.media, clip.frames) {
                if n != clip.frames {
                    return Err("Longueur de clip incohérente.".into());
                }
                continue;
            }
            total += clip.pcm.len();
            if total > crate::model::MAX_PROJECT_SAMPLES {
                return Err("Projet supérieur à 512 Mio d’audio.".into());
            }
            for sample in clip.pcm.iter() {
                out.write_all(&sample.to_le_bytes())
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_fx_is_a_label_and_mix_only() {
        let session = br#"{"version":1,"project":{"bars":1,"bpm":120,"master":1,"tracks":[{"name":"Test","volume":1,"pan":0,"mute":false,"solo":false,"instrument":"keys","notes":[]}]},"effect":{"file":"demo.clap","name":"Fluent","mix":72,"enabled":true}}"#;
        let doc = parse(session).unwrap();
        let fx = doc.effect.unwrap();
        assert_eq!(fx.wet(), 0.72);
        assert_eq!(fx.file, "demo.clap");
        let text = std::str::from_utf8(session).unwrap();
        for path in ["../demo.clap", r"C:\\demo.clap", ""] {
            assert!(parse(text.replace("demo.clap", path).as_bytes()).is_err());
        }
        assert!(parse(text.replace("72", "101").as_bytes()).is_err());
    }
    #[test]
    fn interrupted_write_retains_project() {
        let path = std::env::temp_dir().join(format!(
            "fluent-{}-roundtrip-test.fluent",
            std::process::id()
        ));
        let p:Project=serde_json::from_str(r#"{"bpm":100,"bars":2,"tracks":[{"name":"Test","instrument":"pad","notes":[{"pitch":62,"step":1,"length":2,"velocity":60}],"mute":false,"solo":false,"pan":0,"volume":0.65}],"master":0.8}"#).unwrap();
        save(&path, &p, None, vec![]).unwrap();
        assert!(write(&path, |w| {
            w.write_all(b"broken").unwrap();
            Err("interruption".into())
        })
        .is_err());
        assert_eq!(parse(&read(&path).unwrap()).unwrap().project, p);
        std::fs::remove_file(&path).unwrap();
    }
}
