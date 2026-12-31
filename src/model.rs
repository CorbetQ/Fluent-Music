use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Project {
    #[serde(default)]
    pub mix: crate::mixer::MixSettings,
    #[serde(default)]
    pub mastering: crate::mastering::MasterSettings,
    pub bpm: f32,
    pub bars: u32,
    pub tracks: Vec<Track>,
    pub master: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Track {
    #[serde(flatten, default)]
    pub audio: AudioClip,
    #[serde(default)]
    pub uid: u32,
    pub name: String,
    pub instrument: String,
    pub volume: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub notes: Vec<Note>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioClip {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub media: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub peaks: Vec<f32>,
    pub offset: u32,
    pub frames: u32,
    #[serde(skip)]
    pub pcm: std::sync::Arc<Vec<f32>>,
}
pub const MAX_AUDIO_FRAMES: usize = 600 * 48_000;
pub const MAX_PROJECT_SAMPLES: usize = 128 * 1024 * 1024;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Note {
    pub step: u32,
    pub length: u32,
    pub pitch: u8,
    pub velocity: u8,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FontRef {
    pub file: PathBuf,
    #[serde(default)]
    pub embedded: bool,
    pub bank: u16,
    pub program: u8,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EffectRef {
    pub file: String,
    pub name: String,
    pub mix: u8,
    pub enabled: bool,
}
#[cfg(test)]
impl EffectRef {
    pub fn wet(&self) -> f32 {
        if self.enabled {
            f32::from(self.mix) / 100.
        } else {
            0.
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub version: u32,
    pub project: Project,
    pub font: Option<FontRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<EffectRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<Slot>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Point {
    pub step: u32,
    pub value: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Parameter {
    pub id: u32,
    pub name: String,
    pub value: f64,
    #[serde(default)]
    pub points: Vec<Point>,
}
impl Parameter {
    pub fn at(&self, step: f64) -> f64 {
        let n = self.points.partition_point(|p| f64::from(p.step) <= step);
        if n == 0 {
            return self.points.first().map_or(self.value, |p| p.value);
        }
        let start = &self.points[n - 1];
        if let Some(end) = self.points.get(n) {
            let t = (step - start.step as f64) / (end.step - start.step) as f64;
            start.value + (end.value - start.value) * t
        } else {
            start.value
        }
    }
    pub fn valid(&self) -> bool {
        self.name.len() <= 1024
            && (0.0..=1.0).contains(&self.value)
            && self.points.len() <= 1024
            && self
                .points
                .iter()
                .all(|p| p.step < 1024 && (0.0..=1.0).contains(&p.value))
            && self.points.windows(2).all(|p| p[0].step < p[1].step)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Slot {
    pub id: u32,
    pub bus: u32,
    pub instrument: bool,
    pub file: String,
    pub name: String,
    pub mix: u8,
    pub enabled: bool,
    pub params: Vec<Parameter>,
}
impl Slot {
    pub fn wet(&self) -> f32 {
        if self.enabled {
            self.mix as f32 / 100.
        } else {
            0.
        }
    }
}
pub fn validate_slots(slots: &[Slot], project: &Project) -> Result<(), String> {
    let mut ids = std::collections::HashSet::new();
    let mut instruments = std::collections::HashSet::new();
    let mut total = 0usize;
    if slots.len() > 16 {
        return Err("Limite de 16 modules par projet.".into());
    }
    for s in slots {
        let mut params = std::collections::HashSet::new();
        total += s.params.iter().map(|p| p.points.len()).sum::<usize>();
        if s.id == 0
            || !ids.insert(s.id)
            || s.mix > 100
            || s.name.len() > 1024
            || s.file.is_empty()
            || s.file.len() > 1024
            || s.file.contains(['/', '\\', ':'])
            || (s.bus != 0 && !project.tracks.iter().any(|t| t.uid == s.bus))
            || (s.instrument && (s.bus == 0 || !instruments.insert(s.bus)))
            || total > 32768
            || s.params.len() > 256
            || s.params.iter().any(|p| !p.valid() || !params.insert(p.id))
        {
            return Err("Chaîne de plugins ou courbe d’automatisation invalide.".into());
        }
    }
    Ok(())
}
impl Project {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=64).contains(&self.bars)
            || !(30.0..=300.0).contains(&self.bpm)
            || !(1..=32).contains(&self.tracks.len())
            || !(0.0..=1.5).contains(&self.master)
        {
            return Err("Projet non valide. Limites actuelles de 1 à 64 mesures, 30 à 300 BPM et 1 à 32 pistes.".into());
        }
        self.mix.validate()?;
        self.mastering.validate()?;
        let mut seen = std::collections::HashSet::new();
        if self
            .tracks
            .iter()
            .any(|t| t.uid != 0 && !seen.insert(t.uid))
        {
            return Err("Identifiant de piste dupliqué.".into());
        }
        let mut count = 0;
        for t in &self.tracks {
            count += t.notes.len();
            let a = &t.audio;
            if t.instrument == "audio" {
                if !t.notes.is_empty()
                    || a.media.is_empty()
                    || a.media.len() > 64
                    || !a
                        .media
                        .bytes()
                        .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'-' | b'_'))
                    || !(1..=MAX_AUDIO_FRAMES).contains(&(a.frames as usize))
                    || a.offset >= self.bars * 16
                    || a.peaks.len() > 2048
                    || a.peaks.iter().any(|v| !(0.0..=1.0).contains(v))
                {
                    return Err("Clip audio ou position hors limites.".into());
                }
            } else if !a.media.is_empty() || !a.peaks.is_empty() || a.frames != 0 {
                return Err("Échantillon associé à une piste MIDI.".into());
            }
            if t.name.len() > 1024
                || !(0.0..=1.5).contains(&t.volume)
                || !(-1.0..=1.0).contains(&t.pan)
                || !matches!(
                    t.instrument.as_str(),
                    "keys" | "bass" | "lead" | "pad" | "kick" | "snare" | "hat" | "sf2" | "audio"
                )
            {
                return Err("Instrument ou réglage de piste non valide.".into());
            }
            if count > 100_000
                || t.notes.iter().any(|n| {
                    n.length == 0
                        || n.step.saturating_add(n.length) > self.bars * 16
                        || n.pitch > 127
                        || !(1..=127).contains(&n.velocity)
                })
            {
                return Err("Note hors du morceau ou limite de 100 000 notes dépassée.".into());
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_overflow() {
        let p = Project {
            mix: Default::default(),
            mastering: Default::default(),
            bpm: 120.,
            bars: 1,
            master: 1.,
            tracks: vec![Track {
                audio: Default::default(),
                uid: 0,
                name: "a".into(),
                instrument: "pad".into(),
                mute: false,
                solo: false,
                volume: 0.6,
                pan: 0.,
                notes: vec![Note {
                    step: u32::MAX,
                    length: 1,
                    velocity: 85,
                    pitch: 62,
                }],
            }],
        };
        assert!(p.validate().is_err());
    }
}
