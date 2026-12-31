use crate::{
    audio::{Command, Output, RATE},
    engine::PreparedSoundFont,
    files, media, midi,
    model::{FontRef, Project},
};
use rustysynth::SoundFont;
use serde_json::{json, Value};
use std::{
    io::Write,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    sync::{atomic::Ordering::Relaxed, Arc},
};
use windows::{
    core::{PCWSTR, PWSTR},
    Win32::{Foundation::HWND, UI::Controls::Dialogs::*},
};

fn choose(hwnd: HWND, ext: &str, save: bool) -> Option<PathBuf> {
    let title = match ext {
        "mid" => "Fichier MIDI",
        "sf2" => "Banque SoundFont",
        "wav" => "Audio Wave",
        "aiff" => "Audio AIFF",
        "mp3" => "MP3",
        "ogg" => "Ogg Vorbis",
        "flac" => "Audio FLAC",
        _ => "Projet Fluent Music",
    };
    let filter = if ext == "audio" {
        "Audio (WAV, AIFF, FLAC, MP3, Ogg Vorbis)\0*.wav;*.aif;*.aiff;*.flac;*.mp3;*.ogg;*.oga\0\0"
            .to_string()
    } else if ext == "fx" {
        "Effets Windows x64 (*.vst3, *.clap)\0*.vst3;*.clap\0VST3\0*.vst3\0CLAP\0*.clap\0\0"
            .to_string()
    } else {
        format!("{title} (*.{ext})\0*.{ext}\0\0")
    }
    .encode_utf16()
    .collect::<Vec<_>>();
    let suffix = format!("{ext}\0").encode_utf16().collect::<Vec<_>>();
    let mut file = vec![0u16; 32768];
    let mut options = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrDefExt: if matches!(ext, "fx" | "audio") {
            PCWSTR::null()
        } else {
            PCWSTR(suffix.as_ptr())
        },
        nFilterIndex: 1,
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        Flags: OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut options)
        } else {
            GetOpenFileNameW(&mut options)
        }
    };
    if !ok.as_bool() {
        return None;
    }
    let n = file.iter().position(|v| *v == 0)?;
    Some(PathBuf::from(std::ffi::OsString::from_wide(&file[..n])))
}

type ImportResult = Result<(String, crate::model::AudioClip), String>;
pub struct Studio {
    media: std::collections::HashMap<String, Arc<Vec<f32>>>,
    importing: Option<std::sync::mpsc::Receiver<ImportResult>>,
    output: Output,
    project: Option<Arc<Project>>,
    bank: Option<Arc<SoundFont>>,
    reference: Option<FontRef>,
    status: String,
    pub dirty: bool,
    rack: crate::rack::Rack,
    catalog: crate::catalog::Catalog,
    pub exporting: Option<std::sync::mpsc::Receiver<Result<Value, String>>>,
    diagnostic: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
}
impl Studio {
    pub fn new() -> Self {
        let mut catalog = crate::catalog::Catalog::default();
        catalog.start();
        Self {
            catalog,
            media: Default::default(),
            importing: None,
            output: Output::start(),
            project: None,
            bank: None,
            reference: None,
            status: "Initialisation".into(),
            dirty: false,
            rack: Default::default(),
            exporting: None,
            diagnostic: None,
        }
    }
    fn send(&self, c: Command) -> Result<(), String> {
        self.output
            .tx
            .send(c)
            .map_err(|_| "Le moteur audio est arrêté.".into())
    }
    pub fn tick(&mut self) -> Value {
        if let Some(rx) = &self.importing {
            let result = match rx.try_recv() {
                Ok(v) => Some(v),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Import audio interrompu.".into()))
                }
                _ => None,
            };
            if let Some(res) = result {
                self.importing = None;
                return match res {
                    Ok((name, a)) => {
                        if self.media.values().map(|x| x.len()).sum::<usize>() + a.pcm.len()
                            > crate::model::MAX_PROJECT_SAMPLES
                        {
                            return json!({"type":"error","message":"Limite de 512 Mio audio. Enregistre et rouvre le projet pour libérer les clips supprimés."});
                        }
                        self.media.insert(a.media.clone(), a.pcm);
                        json!({"type":"audioImported","name":name,"media":a.media,"frames":a.frames,"peaks":a.peaks})
                    }
                    Err(e) => json!({"type":"error","message":e}),
                };
            }
        }
        if let Some(rx) = &self.exporting {
            match rx.try_recv() {
                Ok(result) => {
                    self.exporting = None;
                    return result
                        .unwrap_or_else(|message| json!({"type":"wavError","message":message}));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.exporting = None;
                    return json!({"type":"wavError","message":"Export audio interrompu."});
                }
                _ => {}
            }
        }
        if let Some(v) = self.catalog.poll() {
            return v;
        }
        if let Some(v) = self.rack.poll(&self.output) {
            if v["changed"] == true {
                self.dirty = true;
            }
            return v;
        }
        if let Some(Ok(v)) = self.diagnostic.as_ref().map(|d| d.try_recv()) {
            self.diagnostic = None;
            return match v {
                Ok(text) => json!({"type":"bridge","message":text}),
                Err(text) => json!({"type":"error","message":text}),
            };
        }
        for event in self.output.events.try_iter() {
            self.status = event
        }
        let m = &self.output.meter;
        json!({
            "type":"meter","loudness":m.loudness.each_ref().map(|x|f32::from_bits(x.load(Relaxed))),"step":f64::from_bits(m.step.load(Relaxed)),
            "left":f32::from_bits(m.left.load(Relaxed)), "right":f32::from_bits(m.right.load(Relaxed)),
            "frames":m.buffer_frames.load(Relaxed), "latency_us":m.stream_latency_us.load(Relaxed),
            "status":self.status,"missed":self.rack.missed()
        })
    }
    fn set_project(&mut self, mut p: Project) -> Result<(), String> {
        p.validate()?;
        for t in p.tracks.iter_mut().filter(|t| t.instrument == "audio") {
            let pcm = self
                .media
                .get(&t.audio.media)
                .filter(|pcm| pcm.len() == t.audio.frames as usize * 2)
                .ok_or("Clip audio introuvable.")?;
            t.audio.pcm = pcm.clone();
        }
        let p = Arc::new(p);
        self.send(Command::Project(p.clone()))?;
        self.project = Some(p);
        Ok(())
    }
    fn preset(
        &mut self,
        b: Arc<SoundFont>,
        file: PathBuf,
        index: usize,
        embedded: bool,
    ) -> Result<Value, String> {
        let presets = b.get_presets();
        let p = presets.get(index).ok_or("Son introuvable.")?;
        let bank = p.get_bank_number() as u16;
        let program = p.get_patch_number() as u8;
        let ready = PreparedSoundFont::new(&b, RATE, bank, program)?;
        self.send(Command::Font(Some(ready)))?;
        let names = presets
            .iter()
            .map(|p| {
                format!(
                    "{} · {} / {}",
                    p.get_name(),
                    p.get_bank_number(),
                    p.get_patch_number()
                )
            })
            .collect::<Vec<_>>();
        let msg = json!({"type":"bank","file":file,"name":p.get_name(),"presets":names,"index":index,"embedded":embedded});
        self.reference = Some(FontRef {
            file,
            embedded,
            bank,
            program,
        });
        self.bank = Some(b);
        self.dirty = true;
        Ok(msg)
    }
    pub fn command(&mut self, hwnd: HWND, mut msg: Value) -> Result<Value, String> {
        let key = msg["type"].as_str().unwrap_or("").to_string();
        let n = |s: &str| msg[s].as_u64().unwrap_or(0);
        let t = n("track").min(31) as usize;
        let pitch = n("pitch").min(127) as u8;
        match key.as_str() {
            "sync" => {
                self.dirty = true;
                let project =
                    serde_json::from_value(msg["project"].take()).map_err(|e| e.to_string())?;
                self.set_project(project)?;
                self.dirty = msg["dirty"].as_bool().unwrap_or(true);
                if let Some(v) = self
                    .rack
                    .reconcile(&self.output, self.project.as_ref().unwrap())
                {
                    return Ok(v);
                }
            }
            "meterReset" => self.send(Command::MeterReset)?,
            "audioImport" => {
                if self.importing.is_some() {
                    return Err("Un import est déjà en cours.".into());
                }
                let Some(path) = choose(hwnd, "audio", false) else {
                    return Ok(Value::Null);
                };
                let (tx, rx) = std::sync::mpsc::channel();
                self.importing = Some(rx);
                std::thread::spawn(move || {
                    let _ = tx.send(media::import(&path));
                });
                return Ok(json!({"type":"importing"}));
            }
            "new" => {
                self.importing = None;
                self.media.clear();
                self.reference = None;
                self.bank = None;
                self.send(Command::Font(None))?;
                self.rack.reset(&self.output, vec![]);
                return Ok(self.rack.view());
            }
            "pluginScan" => {
                self.catalog.start();
                return Ok(Value::Null);
            }
            kind if kind.starts_with("plugin") => {
                let p = self.project.as_ref().ok_or("Projet absent.")?;
                let answer = (|| -> Result<Value, String> {
                    let selected = if matches!(kind, "pluginAdd" | "pluginLink") {
                        if let Some(idx) = msg["index"].as_u64() {
                            Some(self.catalog.pick(idx)?)
                        } else {
                            choose(hwnd, "fx", false)
                        }
                    } else {
                        None
                    };
                    self.rack.command(&self.output, p, &msg, selected)
                })();
                let v = answer.unwrap_or_else(|e| {
                    let mut v = self.rack.view();
                    v["error"] = json!(e);
                    v
                });
                if v["changed"] == true {
                    self.dirty = true;
                }
                return Ok(v);
            }
            "bridge" => {
                if self.diagnostic.is_none() {
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.diagnostic = Some(rx);
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::bridge_test());
                    });
                }
            }
            "preview" => {
                let p = Project {
                    mix: Default::default(),
                    mastering: Default::default(),
                    bpm: 120.,
                    bars: 1,
                    master: 0.7,
                    tracks: vec![crate::model::Track {
                        audio: Default::default(),
                        uid: 0,
                        name: "Aperçu".into(),
                        instrument: msg["instrument"].as_str().unwrap_or("").into(),
                        mute: false,
                        solo: false,
                        volume: 0.75,
                        pan: 0.,
                        notes: vec![crate::model::Note {
                            step: 0,
                            length: 2,
                            pitch,
                            velocity: 102,
                        }],
                    }],
                };
                p.validate()?;
                self.send(Command::Preview(Arc::new(p)))?;
            }
            "on" => self.send(Command::On(t, pitch, n("velocity").clamp(1, 127) as u8))?,
            "off" => self.send(Command::Off(t, pitch))?,
            "play" => self.send(Command::Play(msg["value"] == true))?,
            "loop" => self.send(Command::Loop(msg["value"] == true))?,
            "seek" => self.send(Command::Seek(n("step").min(1024) as u32))?,
            "open" | "import" => {
                let from_midi = key == "import";
                let Some(path) = choose(hwnd, if from_midi { "mid" } else { "fluent" }, false)
                else {
                    return Ok(Value::Null);
                };
                let (p, r, fx) = if from_midi {
                    (midi::decode(&files::read(&path)?)?, None, vec![])
                } else {
                    let doc = files::load(&path)?;
                    {
                        let mut slots = doc.slots;
                        if slots.is_empty() {
                            if let Some(f) = doc.effect {
                                slots.push(crate::model::Slot {
                                    id: 1,
                                    bus: 0,
                                    instrument: false,
                                    file: f.file,
                                    name: f.name,
                                    enabled: f.enabled,
                                    mix: f.mix,
                                    params: vec![],
                                });
                            }
                        }
                        (doc.project, doc.font, slots)
                    }
                };
                p.validate()?;
                let mut loaded = Value::Null;
                if let Some(r) = r.as_ref().filter(|r| r.embedded) {
                    let bank = files::internal_bank()?;
                    let index = bank
                        .get_presets()
                        .iter()
                        .position(|p| {
                            p.get_bank_number() == r.bank as i32
                                && p.get_patch_number() == r.program as i32
                        })
                        .ok_or("Son Porcelaine non disponible dans cette version.")?;
                    loaded = self.preset(bank, "Porcelaine.sf2".into(), index, true)?;
                } else {
                    self.send(Command::Font(None))?;
                    self.bank = None;
                    self.reference = r;
                }
                self.send(Command::Play(false))?;
                self.send(Command::Seek(0))?;
                self.importing = None;
                self.media = p
                    .tracks
                    .iter()
                    .filter(|t| t.instrument == "audio")
                    .map(|t| (t.audio.media.clone(), t.audio.pcm.clone()))
                    .collect();
                self.set_project(p)?;
                self.rack.reset(&self.output, fx);
                self.dirty = from_midi;
                return Ok(
                    json!({"type":"opened","name":path.file_stem().unwrap_or_default().to_string_lossy(),"project":self.project.as_deref(),"font":self.reference,"loaded":loaded,"dirty":self.dirty,"rack":self.rack.view()}),
                );
            }
            "save" | "wav" | "midi" => {
                let format = msg["format"].as_str().unwrap_or("wav").to_owned();
                let effect = if key == "wav" {
                    if !matches!(
                        format.as_str(),
                        "wav" | "flac" | "aiff" | "ogg" | "mp3" | "stems"
                    ) {
                        return Err("Format audio inconnu.".into());
                    }
                    if self.exporting.is_some() {
                        return Err("Un export est déjà en cours.".into());
                    }
                    self.rack.export(format == "stems")?
                } else {
                    vec![]
                };
                let current: Project =
                    serde_json::from_value(msg["project"].take()).map_err(|e| e.to_string())?;
                self.set_project(current)?;
                let p = self.project.as_ref().ok_or("Projet absent.")?;
                let ext = match key.as_str() {
                    "wav" if format != "stems" => format.as_str(),
                    "wav" => "wav",
                    "midi" => "mid",
                    _ => "fluent",
                };
                let Some(path) = choose(hwnd, ext, true) else {
                    return Ok(Value::Null);
                };
                if !path
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case(ext))
                {
                    return Err(format!("Le fichier doit avoir l’extension .{ext}."));
                }
                match key.as_str() {
                    "save" => {
                        let font = if p.tracks.iter().any(|t| t.instrument == "sf2") {
                            self.reference.clone()
                        } else {
                            None
                        };
                        files::save(&path, p, font, self.rack.saved())?;
                        self.dirty = false;
                    }
                    "midi" => {
                        let data = midi::encode(p)?;
                        files::write(&path, |f| f.write_all(&data).map_err(|e| e.to_string()))?;
                    }
                    _ => {
                        let ready = match (&self.bank, &self.reference) {
                            (Some(b), Some(r)) => {
                                Some(PreparedSoundFont::new(b, RATE, r.bank, r.program)?)
                            }
                            _ => None,
                        };
                        let project = p.clone();
                        let (tx, rx) = std::sync::mpsc::channel();
                        self.exporting = Some(rx);
                        std::thread::spawn(move || {
                            let result = media::export(&path, &format, project, ready, effect);
                            let _=tx.send(result.map(|message|json!({"type":"written","kind":"wav","message":message,"file":path.file_name().unwrap_or_default().to_string_lossy()})));
                        });
                        return Ok(json!({"type":"exporting"}));
                    }
                }
                return Ok(
                    json!({"type":"written","kind":key,"name":path.file_stem().unwrap_or_default().to_string_lossy(),"file":path.file_name().unwrap_or_default().to_string_lossy()}),
                );
            }
            "builtin" => {
                return self.preset(files::internal_bank()?, "Porcelaine.sf2".into(), 0, true);
            }
            "sf2" => {
                let Some(path) = choose(hwnd, "sf2", false) else {
                    return Ok(Value::Null);
                };
                let file = PathBuf::from(path.file_name().ok_or("Nom de banque invalide.")?);
                let b = files::bank(&path)?;
                let i = self
                    .reference
                    .as_ref()
                    .filter(|r| r.file == file)
                    .and_then(|r| {
                        b.get_presets().iter().position(|p| {
                            p.get_bank_number() == i32::from(r.bank)
                                && p.get_patch_number() == i32::from(r.program)
                        })
                    })
                    .unwrap_or(0);
                return self.preset(b, file, i, false);
            }
            "preset" => {
                let bank = self.bank.clone().ok_or("Charger une banque SF2.")?;
                let file = self
                    .reference
                    .as_ref()
                    .ok_or("Référence de banque absente.")?
                    .file
                    .clone();
                return self.preset(
                    bank,
                    file,
                    n("index") as usize,
                    self.reference.as_ref().is_some_and(|r| r.embedded),
                );
            }
            _ => return Err("Commande inconnue.".into()),
        }
        Ok(Value::Null)
    }
}
