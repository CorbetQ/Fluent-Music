use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Project {
    pub bpm: f32,
    pub bars: u32,
    pub tracks: Vec<Track>,
    pub master: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Track {
    pub name: String,
    pub instrument: String,
    pub volume: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub notes: Vec<Note>,
}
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
        let mut count = 0;
        for t in &self.tracks {
            count += t.notes.len();
            if t.name.len() > 1024
                || !(0.0..=1.5).contains(&t.volume)
                || !(-1.0..=1.0).contains(&t.pan)
                || !matches!(
                    t.instrument.as_str(),
                    "keys" | "bass" | "lead" | "pad" | "kick" | "snare" | "hat" | "sf2"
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
            bpm: 120.,
            bars: 1,
            master: 1.,
            tracks: vec![Track {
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
