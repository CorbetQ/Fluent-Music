//! Standard MIDI Files. Une double croche vaut 120 ticks à l'export.
//! Les positions importées sont arrondies sur la grille du projet.
use crate::model::{Note, Project, Track};
use std::collections::{HashMap, VecDeque};

const PPQN: u16 = 480;
const TICKS: u32 = PPQN as u32 / 4;
const MAX_STEPS: u32 = 64 * 16;
const MAX_NOTES: usize = 100_000;
const DRUMS: u8 = 9; // canal MIDI 10
const TOO_LONG: &str = "Le fichier MIDI dépasse la limite de 64 mesures à 4/4.";
const TOO_MANY: &str =
    "Le fichier MIDI dépasse 32 pistes après séparation des canaux et de la batterie.";

fn drum(pitch: u8) -> &'static str {
    match pitch {
        35 | 36 | 41 | 43 | 45 | 47 | 48 | 50 => "kick",
        42 | 44 | 46 | 49 | 51..=59 => "hat",
        _ => "snare",
    }
}

fn family(program: u8) -> &'static str {
    match program {
        32..=39 => "bass",
        40..=55 | 88..=103 => "pad",
        56..=87 => "lead",
        _ => "keys",
    }
}

fn write_vlq(dst: &mut Vec<u8>, value: u32) {
    for shift in [21, 14, 7] {
        if value >> shift != 0 {
            dst.push(((value >> shift) as u8 & 127) | 128);
        }
    }
    dst.push(value as u8 & 127);
}

fn write_track(dst: &mut Vec<u8>, mut body: Vec<u8>, tail: u32) {
    write_vlq(&mut body, tail);
    body.extend_from_slice(&[0xff, 0x2f, 0]);
    dst.extend_from_slice(b"MTrk");
    dst.extend_from_slice(&(body.len() as u32).to_be_bytes());
    dst.extend_from_slice(&body);
}

fn write_text(dst: &mut Vec<u8>, kind: u8, text: &str) {
    dst.extend_from_slice(&[0, 0xff, kind]);
    write_vlq(dst, text.len() as u32);
    dst.extend_from_slice(text.as_bytes());
}

/// Exporte toutes les pistes, y compris les pistes en sourdine ou sans notes.
/// Le format MIDI ne stocke ni les sons SF2 ni les états des effets du projet.
pub fn encode(project: &Project) -> Result<Vec<u8>, String> {
    if !(30.0..=300.0).contains(&project.bpm)
        || !(1..=64).contains(&project.bars)
        || !(1..=32).contains(&project.tracks.len())
    {
        return Err("Export MIDI impossible : vérifier le tempo, la durée et les pistes.".into());
    }
    let mut dst = b"MThd\0\0\0\x06\0\x01".to_vec();
    dst.extend_from_slice(&(project.tracks.len() as u16 + 1).to_be_bytes());
    dst.extend_from_slice(&PPQN.to_be_bytes());
    let end = project.bars * 16 * TICKS;
    let micros = (60_000_000.0 / project.bpm).round() as u32;
    let mut conductor = vec![0, 0xff, 0x51, 3];
    conductor.extend_from_slice(&micros.to_be_bytes()[1..]);
    conductor.extend_from_slice(&[0, 0xff, 0x58, 4, 4, 2, 24, 8]);
    write_track(&mut dst, conductor, end);

    let mut melodic = 0u8;
    let mut count = 0;
    for track in &project.tracks {
        count += track.notes.len();
        if count > MAX_NOTES || track.name.len() > 4096 {
            return Err(
                "Export MIDI limité à 100 000 notes et 4 096 octets par nom de piste.".into(),
            );
        }
        let (program, drum_key) = match track.instrument.as_str() {
            "kick" => (0, Some(36)),
            "snare" => (0, Some(38)),
            "hat" => (0, Some(42)),
            "bass" => (33, None),
            "keys" | "sf2" => (0, None),
            "pad" => (89, None),
            "lead" => (80, None),
            _ => {
                return Err(format!(
                    "Instrument inconnu sur la piste « {} ».",
                    track.name
                ))
            }
        };
        let (port, channel) = if drum_key.is_some() {
            (0, DRUMS)
        } else {
            let slot = melodic % 15;
            let port = melodic / 15;
            melodic += 1;
            (port, if slot >= DRUMS { slot + 1 } else { slot })
        };
        let mut body = Vec::new();
        write_text(&mut body, 3, &track.name);
        write_text(&mut body, 4, &track.instrument);
        body.extend_from_slice(&[0, 0xff, 0x21, 1, port]);
        if channel != DRUMS {
            let volume = (track.volume.clamp(0.0, 1.5) * 127.0 / 1.5).round() as u8;
            let pan = ((track.pan.clamp(-1.0, 1.0) + 1.0) * 63.5).round() as u8;
            body.extend_from_slice(&[0, 0xc0 | channel, program]);
            body.extend_from_slice(&[0, 0xb0 | channel, 7, volume, 0, 0xb0 | channel, 10, pan]);
        }
        let mut events = Vec::with_capacity(track.notes.len() * 2);
        for n in &track.notes {
            if n.length == 0
                || n.step.saturating_add(n.length) > project.bars * 16
                || n.pitch > 127
                || !(1..=127).contains(&n.velocity)
            {
                return Err(format!(
                    "Note MIDI invalide ou hors du morceau sur « {} ».",
                    track.name
                ));
            }
            let pitch = match drum_key {
                Some(key) if drum(n.pitch) != track.instrument => key,
                _ => n.pitch,
            };
            events.push((n.step, 0x90 | channel, pitch, n.velocity));
            events.push((n.step + n.length, 0x80 | channel, pitch, 0));
        }
        // À position égale, couper les notes avant de les redéclencher.
        events.sort_by_key(|e| (e.0, e.1));
        let mut last = 0;
        for (step, status, pitch, velocity) in events {
            let now = step * TICKS;
            write_vlq(&mut body, now - last);
            body.extend_from_slice(&[status, pitch, velocity]);
            last = now;
        }
        write_track(&mut dst, body, end - last);
    }
    Ok(dst)
}

fn take<'a>(input: &mut &'a [u8], n: usize) -> Result<&'a [u8], String> {
    if n > input.len() {
        return Err("Fichier MIDI tronqué.".into());
    }
    let (slice, rest) = input.split_at(n);
    *input = rest;
    Ok(slice)
}

fn byte(input: &mut &[u8]) -> Result<u8, String> {
    Ok(take(input, 1)?[0])
}

fn vlq(input: &mut &[u8]) -> Result<u32, String> {
    let mut value = 0;
    for _ in 0..4 {
        let b = byte(input)?;
        value = (value << 7) | u32::from(b & 127);
        if b & 128 == 0 {
            return Ok(value);
        }
    }
    Err("Entier MIDI de longueur variable invalide.".into())
}

fn chunk<'a>(input: &mut &'a [u8], kind: &[u8; 4]) -> Result<&'a [u8], String> {
    if take(input, 4)? != kind {
        return Err("Bloc MIDI invalide. Un fichier .mid standard est attendu.".into());
    }
    let b = take(input, 4)?;
    let len = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    take(input, len as usize)
}

#[derive(Default)]
struct Song {
    ppqn: u32,
    micros: Option<u32>,
    steps: u32,
    tracks: Vec<Track>,
    notes: usize,
}

// Indices stables jusqu'à la fin du décodage de la piste source.
type NoteId = (usize, usize);

impl Song {
    fn finish(&mut self, (track, index): NoteId, step: u32) {
        let n = &mut self.tracks[track].notes[index];
        n.length = step.saturating_sub(n.step).max(1);
        self.steps = self.steps.max(n.step + n.length);
    }

    fn set_tempo(&mut self, data: &[u8], tick: u32) -> Result<(), String> {
        let [a, b, c] = data else {
            return Err("Événement de tempo MIDI invalide.".into());
        };
        let value = u32::from_be_bytes([0, *a, *b, *c]);
        if !(200_000..=2_000_000).contains(&value) {
            return Err("Le tempo MIDI doit être compris entre 30 et 300 BPM.".into());
        }
        if (tick != 0 || self.micros.is_some()) && value != self.micros.unwrap_or(500_000) {
            return Err("Les changements de tempo MIDI ne sont pas encore pris en charge.".into());
        }
        self.micros = Some(value);
        Ok(())
    }

    fn read_track(&mut self, mut input: &[u8]) -> Result<(), String> {
        let first = self.tracks.len();
        let mut name = String::new();
        let mut label = "";
        let mut tick = 0u32;
        let mut running = 0;
        let mut programs = [0; 16];
        let mut volume = [1.0; 16];
        let mut pan = [0.0; 16];
        let mut sustain = [false; 16];
        let mut held: [Vec<NoteId>; 16] = std::array::from_fn(|_| Vec::new());
        let mut active: HashMap<(usize, u8), VecDeque<NoteId>> = HashMap::new();
        let mut parts = HashMap::new();
        let end = loop {
            if input.is_empty() {
                return Err("Marqueur de fin de piste MIDI manquant.".into());
            }
            tick += vlq(&mut input)?;
            if tick > MAX_STEPS * self.ppqn / 4 {
                return Err(TOO_LONG.into());
            }
            let step = (tick * 4 + self.ppqn / 2) / self.ppqn;
            let status = match input.first() {
                Some(128..=255) => byte(&mut input)?,
                Some(_) if running != 0 => running,
                _ => return Err("Statut MIDI absent ou invalide.".into()),
            };
            if status >= 0xf0 {
                running = 0;
                let kind = match status {
                    0xff => Some(byte(&mut input)?),
                    0xf0 | 0xf7 => None,
                    _ => return Err("Message système MIDI invalide.".into()),
                };
                let len = vlq(&mut input)? as usize;
                let data = take(&mut input, len)?;
                match kind {
                    Some(0x03) => {
                        if len > 4096 {
                            return Err("Nom de piste MIDI trop long.".into());
                        }
                        name = String::from_utf8_lossy(data).trim_matches('\0').to_owned();
                    }
                    Some(0x04) => label = std::str::from_utf8(data).unwrap_or(""),
                    Some(0x2f) => {
                        if len != 0 || !input.is_empty() {
                            return Err("Fin de piste MIDI invalide.".into());
                        }
                        break step;
                    }
                    Some(0x51) => self.set_tempo(data, tick)?,
                    Some(0x58) if !matches!(data, [4, 2, _, _]) => {
                        return Err("Seule la signature rythmique 4/4 est prise en charge.".into());
                    }
                    _ => {}
                }
                continue;
            }
            running = status;
            let ch = (status & 15) as usize;
            let command = status >> 4;
            let a = byte(&mut input)?;
            let b = if matches!(command, 12 | 13) {
                0
            } else {
                byte(&mut input)?
            };
            if a > 127 || b > 127 {
                return Err("Donnée de canal MIDI invalide.".into());
            }
            match command {
                9 if b != 0 => {
                    if tick == MAX_STEPS * self.ppqn / 4 {
                        return Err(TOO_LONG.into());
                    }
                    self.notes += 1;
                    if self.notes > MAX_NOTES {
                        return Err("Import MIDI limité à 100 000 notes.".into());
                    }
                    let instrument = if ch == DRUMS as usize {
                        drum(a)
                    } else if label == "sf2" {
                        "sf2"
                    } else {
                        family(programs[ch])
                    };
                    let key = (ch, instrument);
                    let track = if let Some(&t) = parts.get(&key) {
                        t
                    } else {
                        if self.tracks.len() == 32 {
                            return Err(TOO_MANY.into());
                        }
                        let t = self.tracks.len();
                        parts.insert(key, t);
                        self.tracks.push(Track {
                            audio: Default::default(),
                            uid: 0,
                            name: String::new(),
                            instrument: instrument.into(),
                            volume: volume[ch],
                            pan: pan[ch],
                            mute: false,
                            solo: false,
                            notes: Vec::new(),
                        });
                        t
                    };
                    let notes = &mut self.tracks[track].notes;
                    active
                        .entry((ch, a))
                        .or_default()
                        .push_back((track, notes.len()));
                    notes.push(Note {
                        step: step.min(MAX_STEPS - 1),
                        pitch: a,
                        velocity: b,
                        length: 1,
                    });
                }
                8 | 9 => {
                    if let Some(id) = active.get_mut(&(ch, a)).and_then(VecDeque::pop_front) {
                        if sustain[ch] {
                            held[ch].push(id);
                        } else {
                            self.finish(id, step);
                        }
                    }
                }
                11 if a == 64 => {
                    sustain[ch] = b >= 64;
                    if !sustain[ch] {
                        for id in held[ch].drain(..) {
                            self.finish(id, step);
                        }
                    }
                }
                11 if a == 7 => volume[ch] = b as f32 * 1.5 / 127.0,
                11 if a == 10 => pan[ch] = (b as f32 - 64.0) / if b < 64 { 64.0 } else { 63.0 },
                12 => programs[ch] = a,
                _ => {}
            }
        };
        self.steps = self.steps.max(end);
        for id in active
            .into_values()
            .flatten()
            .chain(held.into_iter().flatten())
        {
            self.finish(id, end);
        }
        // L'événement Instrument Name conserve aussi les pistes vides du studio.
        if first == self.tracks.len()
            && matches!(
                label,
                "kick" | "snare" | "hat" | "bass" | "keys" | "lead" | "pad" | "sf2"
            )
        {
            if first == 32 {
                return Err(TOO_MANY.into());
            }
            self.tracks.push(Track {
                audio: Default::default(),
                uid: 0,
                name: String::new(),
                instrument: label.into(),
                volume: 1.0,
                pan: 0.0,
                mute: false,
                solo: false,
                notes: Vec::new(),
            });
        }
        let split = self.tracks.len() > first + 1;
        for (i, track) in self.tracks[first..].iter_mut().enumerate() {
            let title = match track.instrument.as_str() {
                "kick" => "Grosse caisse",
                "snare" => "Caisse claire",
                "hat" => "Charleston",
                "bass" => "Basse",
                "pad" => "Nappe",
                "lead" => "Synthé",
                "sf2" => "SoundFont",
                _ => "Clavier",
            };
            track.name = if name.is_empty() {
                format!("{} · {title}", first + i + 1)
            } else if split {
                format!("{name} · {title}")
            } else {
                name.clone()
            };
        }
        Ok(())
    }
}

/// Importe les notes, la pédale de maintien, le tempo fixe et les instruments GM
/// approchés. Les autres contrôleurs et les SysEx ne font pas partie du modèle.
pub fn decode(mut bytes: &[u8]) -> Result<Project, String> {
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("Import MIDI limité à 16 Mio.".into());
    }
    let header = chunk(&mut bytes, b"MThd")?;
    if header.len() < 6 {
        return Err("En-tête MIDI incomplet.".into());
    }
    let format = u16::from_be_bytes([header[0], header[1]]);
    let tracks = u16::from_be_bytes([header[2], header[3]]);
    let ppqn = u16::from_be_bytes([header[4], header[5]]);
    if format > 1 || tracks == 0 || (format == 0 && tracks != 1) {
        return Err(
            "Format MIDI invalide ou non pris en charge. Utiliser un fichier de type 0 ou 1."
                .into(),
        );
    }
    if ppqn == 0 || ppqn & 0x8000 != 0 {
        return Err(
            "Résolution MIDI invalide ou en temps SMPTE. Utiliser des ticks par noire.".into(),
        );
    }
    let mut song = Song {
        ppqn: u32::from(ppqn),
        ..Song::default()
    };
    for index in 1..=tracks {
        let body = chunk(&mut bytes, b"MTrk")?;
        song.read_track(body)
            .map_err(|e| format!("Piste MIDI {index} : {e}"))?;
    }
    if !bytes.is_empty() {
        return Err("Données supplémentaires après la dernière piste MIDI.".into());
    }
    if song.tracks.is_empty() {
        return Err("Le fichier ne contient aucune piste de notes MIDI.".into());
    }
    Ok(Project {
        mix: Default::default(),
        mastering: Default::default(),
        bpm: 60_000_000.0 / song.micros.unwrap_or(500_000) as f32,
        bars: song.steps.max(1).div_ceil(16),
        tracks: song.tracks,
        master: 1.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smf0(data: &[u8]) -> Vec<u8> {
        // 96 ticks par noire, donc une double croche = 24 ticks.
        let mut bytes = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk".to_vec();
        bytes.extend_from_slice(&((data.len() + 4) as u32).to_be_bytes());
        bytes.extend_from_slice(data);
        bytes.extend_from_slice(&[0, 0xff, 0x2f, 0]);
        bytes
    }

    fn track(instrument: &str, pitch: u8) -> Track {
        Track {
            audio: Default::default(),
            uid: 0,
            instrument: instrument.into(),
            name: format!("Essai · {instrument}"),
            volume: 0.8,
            pan: 0.0,
            mute: false,
            solo: false,
            notes: vec![Note {
                step: 17,
                pitch,
                velocity: 113,
                length: 3,
            }],
        }
    }

    #[test]
    fn type_one_keeps_names_tempo_notes_and_trailing_silence() {
        let mut blank = track("lead", 50);
        blank.notes.clear();
        let source = Project {
            mix: Default::default(),
            mastering: Default::default(),
            bpm: 107.5,
            bars: 64,
            master: 1.0,
            tracks: vec![
                track("bass", 45),
                track("kick", 36),
                track("sf2", 60),
                blank,
            ],
        };
        let bytes = encode(&source).unwrap();
        assert_eq!(&bytes[..14], b"MThd\0\0\0\x06\0\x01\0\x05\x01\xe0");
        let result = decode(&bytes).unwrap();
        assert!((result.bpm - source.bpm).abs() < 0.001);
        assert_eq!(result.bars, 64);
        assert_eq!(result.tracks.len(), 4);
        for (src, dst) in source.tracks.iter().zip(result.tracks) {
            assert_eq!(src.name, dst.name);
            assert_eq!(src.instrument, dst.instrument);
            assert_eq!(src.notes.len(), dst.notes.len());
            if let Some(n) = dst.notes.first() {
                assert_eq!(
                    (n.step, n.length, n.velocity, n.pitch),
                    (17, 3, 113, src.notes[0].pitch)
                );
            }
        }
    }

    #[test]
    fn type_zero_splits_gm_drums_and_quantizes_running_status() {
        let bytes = smf0(&[
            0, 0xc3, 34, 15, 0x93, 42, 105, 0, 0x99, 36, 90, 0, 38, 91, 0, 46, 92, 1, 36, 0, 0, 38,
            0, 0, 46, 0, 53, 0x83, 42, 0,
        ]);
        let p = decode(&bytes).unwrap();
        assert_eq!(
            p.tracks
                .iter()
                .map(|t| t.instrument.as_str())
                .collect::<Vec<_>>(),
            ["bass", "kick", "snare", "hat"]
        );
        let n = &p.tracks[0].notes[0];
        assert_eq!((n.step, n.length, n.velocity), (1, 2, 105));
        assert_eq!(p.tracks[3].notes[0].length, 1);
        assert_eq!(p.tracks[3].notes[0].pitch, 46);
        assert_eq!(p.bpm, 120.0);
    }

    #[test]
    fn sustain_and_repeated_key_end_at_release() {
        let p = decode(&smf0(&[
            0, 0xb0, 64, 127, 0, 0x90, 72, 90, 24, 72, 0, 24, 72, 100, 24, 72, 0, 24, 0xb0, 64, 0,
        ]))
        .unwrap();
        let notes = &p.tracks[0].notes;
        assert_eq!((notes[0].length, notes[1].length), (4, 2));
    }

    #[test]
    fn no_silent_truncation_or_overflow() {
        let mut project = Project {
            mix: Default::default(),
            mastering: Default::default(),
            bpm: 120.0,
            bars: 2,
            master: 1.0,
            tracks: (0..32).map(|_| track("keys", 60)).collect(),
        };
        let mut too_many = encode(&project).unwrap();
        assert_eq!(decode(&too_many).unwrap().tracks.len(), 32);
        too_many[11] += 1;
        write_track(&mut too_many, vec![0, 0x90, 50, 127], 1);
        assert!(decode(&too_many).err().unwrap().contains("32 pistes"));
        project.tracks[0].notes[0].length = u32::MAX;
        assert!(encode(&project).is_err());
        let mut too_long = Vec::new();
        write_vlq(&mut too_long, 64 * 4 * 96 + 1);
        too_long.extend_from_slice(&[0x90, 60, 127]);
        assert!(decode(&smf0(&too_long))
            .err()
            .unwrap()
            .contains("64 mesures"));
    }

    #[test]
    fn rejects_truncation_and_invalid_events() {
        let valid = smf0(&[0, 0x90, 60, 127, 24, 60, 0]);
        for n in 0..valid.len() {
            assert!(decode(&valid[..n]).is_err());
        }
        assert!(decode(&smf0(&[0x80; 5])).is_err());
        assert!(decode(&smf0(&[0, 60, 127])).is_err());
        assert!(decode(&smf0(&[0, 0x90, 60, 255])).is_err());
        let mut wrong = valid;
        wrong[9] = 2;
        assert!(decode(&wrong).is_err());
        wrong[9] = 0;
        wrong[12] = 0x80;
        assert!(decode(&wrong).is_err());
    }

    #[test]
    fn rejects_unsupported_timing_instead_of_changing_the_music() {
        let tempo = smf0(&[0, 0x90, 60, 100, 24, 0xff, 0x51, 3, 6, 0x1a, 0x80]);
        assert!(decode(&tempo).err().unwrap().contains("tempo"));
        let meter = smf0(&[0, 0xff, 0x58, 4, 3, 2, 24, 8, 0, 0x90, 60, 100]);
        assert!(decode(&meter).err().unwrap().contains("4/4"));
    }
}
