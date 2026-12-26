//! Master bus. A project can remember settings but never supply an executable path.
use crate::{
    audio::{Command, Output},
    effect::{Health, Host, Live},
    model::EffectRef,
};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{atomic::Ordering::Relaxed, mpsc, Arc},
};

type Loading = mpsc::Receiver<Result<(PathBuf, Host), String>>;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_plugins_are_not_silently_rendered() {
        let mut rack = Rack {
            reference: Some(EffectRef {
                file: "demo.vst3".into(),
                name: "Démo".into(),
                enabled: true,
                mix: 50,
            }),
            ..Rack::default()
        };
        assert!(rack.export().is_err());
        assert!(rack.active.is_none());
        assert!(rack.pending.is_none());
        rack.reference.as_mut().unwrap().enabled = false;
        assert!(rack.export().unwrap().is_none());
        assert!(rack.open("demo.dll".into()).is_err());
    }
}

#[derive(Default)]
pub struct Rack {
    pub reference: Option<EffectRef>,
    active: Option<(PathBuf, Arc<Health>)>,
    pending: Option<Loading>,
    missed: u32,
}

impl Rack {
    pub fn view(&self) -> Value {
        json!({"type":"effect", "effect":self.reference, "connected":self.active.is_some(),
            "loading":self.pending.is_some(),"missed":self.missed})
    }

    pub fn reset(&mut self, output: &Output, reference: Option<EffectRef>) {
        let _ = output.tx.send(Command::Effect(None));
        *self = Self {
            reference,
            ..Self::default()
        };
    }

    pub fn cancel(&mut self) -> Value {
        self.pending = None;
        self.view()
    }

    pub fn missed(&self) -> u32 {
        self.missed
    }

    pub fn open(&mut self, path: PathBuf) -> Result<Value, String> {
        if self.pending.is_some() {
            return Err("Chargement déjà en cours.".into());
        }
        let ext = path.extension().unwrap_or_default();
        if !(ext.eq_ignore_ascii_case("vst3") || ext.eq_ignore_ascii_case("clap")) {
            return Err("Sélectionne un effet .vst3 ou .clap.".into());
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(Host::open(&path).map(|host| (path, host)));
        });
        Ok(self.view())
    }

    pub fn configure(&mut self, output: &Output, mix: u64, enabled: bool) -> Result<Value, String> {
        let fx = self.reference.as_mut().ok_or("Choisis un effet.")?;
        fx.mix = mix.min(100) as u8;
        fx.enabled = enabled;
        output
            .tx
            .send(Command::Wet(fx.wet()))
            .map_err(|_| "Le moteur audio est arrêté.")?;
        Ok(self.view())
    }

    pub fn export(&self) -> Result<Option<(PathBuf, f32)>, String> {
        if self.pending.is_some() {
            return Err("Attends la fin du chargement de l’effet.".into());
        }
        if let Some(fx) = &self.reference {
            if fx.wet() > 0. {
                if let Some((path, health)) = &self.active {
                    if !health.failed.load(Relaxed) {
                        return Ok(Some((path.clone(), fx.wet())));
                    }
                }
                return Err("Relie l’effet de sortie ou désactive-le avant l’export WAV.".into());
            }
        }
        Ok(None)
    }

    pub fn poll(&mut self, output: &Output) -> Option<Value> {
        if let Some(rx) = &self.pending {
            let answer = match rx.try_recv() {
                Ok(v) => Some(v),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("Chargement interrompu.".into())),
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = answer {
                self.pending = None;
                let (path, host) = match result {
                    Ok(v) => v,
                    Err(message) => {
                        let mut v = self.view();
                        v["error"] = json!(message);
                        return Some(v);
                    }
                };
                let file = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let mut fx = EffectRef {
                    name: if host.name.is_empty() {
                        file.clone()
                    } else {
                        host.name.clone()
                    },
                    file,
                    mix: 100,
                    enabled: true,
                };
                if let Some(saved) = self.reference.as_ref().filter(|r| r.file == fx.file) {
                    fx.mix = saved.mix;
                    fx.enabled = saved.enabled;
                }
                let health = host.health.clone();
                let live = Live::new(host, fx.wet());
                if output.tx.send(Command::Effect(Some(live))).is_err() {
                    let mut v = self.view();
                    v["error"] = json!("Le moteur audio est arrêté.");
                    return Some(v);
                }
                self.active = Some((path, health));
                self.reference = Some(fx);
                self.missed = 0;
                let mut v = self.view();
                v["changed"] = json!(true);
                return Some(v);
            }
        }
        if let Some((_, health)) = &self.active {
            if health.failed.load(Relaxed) {
                self.active = None;
                let _ = output.tx.send(Command::Effect(None));
                let mut v = self.view();
                v["error"] = json!(
                    "Effet interrompu. Lecture sans effet. Relie le fichier ou désactive l’effet."
                );
                return Some(v);
            }
            self.missed = health.missed.load(Relaxed);
        }
        None
    }
}
