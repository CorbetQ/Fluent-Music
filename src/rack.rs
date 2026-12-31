//! The saved slot and the user-authorised process have separate lifetimes.
//! Projects can restore an identity and its controls, never a path to execute.
use crate::{
    audio::{Command, Output},
    effect::Host,
    graph::{Control, Node, Router},
    model::{validate_slots, Point, Project, Slot},
};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{
        atomic::Ordering::Relaxed,
        mpsc::{self, Receiver},
        Arc,
    },
};

#[cfg(test)]
mod tests;
struct Pending {
    id: Option<u32>,
    bus: u32,
    instrument: bool,
    result: Receiver<Result<Arc<Host>, String>>,
}
struct Entry {
    slot: Slot,
    host: Option<Arc<Host>>,
}
#[derive(Default)]
pub struct Rack {
    slots: Vec<Entry>,
    loading: Option<Pending>,
    control: Option<Control>,
}
impl Rack {
    pub fn saved(&self) -> Vec<Slot> {
        self.slots.iter().map(|x| x.slot.clone()).collect()
    }
    pub fn view(&self) -> Value {
        let slots: Vec<_> = self
            .slots
            .iter()
            .map(|e| {
                let mut s = json!(e.slot);
                s["connected"] = json!(e.host.is_some());
                s
            })
            .collect();
        json!({"type":"rack","slots":slots,"loading":self.loading.is_some(),"changed":false,"missed":self.missed()})
    }
    pub fn missed(&self) -> u32 {
        self.control.as_ref().map_or(0, |c| c.missed.load(Relaxed))
    }
    fn error(&self, msg: impl Into<String>) -> Value {
        let mut v = self.view();
        v["error"] = json!(msg.into());
        v
    }
    fn update(&mut self, out: &Output, changed: bool) -> Value {
        let nodes: Vec<_> = self
            .slots
            .iter()
            .filter_map(|s| Some(Node::new(s.slot.clone(), s.host.clone()?)))
            .collect();
        if nodes.is_empty() {
            self.control = None;
            let _ = out.tx.send(Command::Router(Router::native()));
        } else if let Some(ctrl) = &self.control {
            if ctrl.nodes.send(nodes).is_err() {
                return self.error("Traitement des plugins arrêté.");
            }
        } else {
            let (router, ctrl) = Router::live(nodes);
            if out.tx.send(Command::Router(router)).is_err() {
                return self.error("Sortie indisponible.");
            }
            self.control = Some(ctrl);
        }
        let mut v = self.view();
        v["changed"] = json!(changed);
        v
    }
    pub fn reset(&mut self, out: &Output, slots: Vec<Slot>) {
        *self = Self {
            slots: slots
                .into_iter()
                .map(|slot| Entry { slot, host: None })
                .collect(),
            ..Self::default()
        };
        let _ = out.tx.send(Command::Router(Router::native()));
    }
    pub fn reconcile(&mut self, out: &Output, p: &Project) -> Option<Value> {
        let exists = |bus: u32| bus == 0 || p.tracks.iter().any(|t| t.uid == bus);
        let prev = self.slots.len();
        self.slots.retain(|e| exists(e.slot.bus));
        let cancel = self.loading.as_ref().is_some_and(|job| !exists(job.bus));
        if cancel {
            self.loading = None;
        }
        if cancel || prev != self.slots.len() {
            Some(self.update(out, true))
        } else {
            None
        }
    }
    pub fn export(&self, stems: bool) -> Result<Vec<(Slot, PathBuf)>, String> {
        if self.loading.is_some() {
            return Err("Attends la fin du chargement.".into());
        }
        self.slots
            .iter()
            .filter(|e| e.slot.wet() > 0. && (!stems || e.slot.bus != 0))
            .map(|e| {
                let host = e
                    .host
                    .as_ref()
                    .filter(|h| !h.failed.load(Relaxed))
                    .ok_or_else(|| {
                        format!(
                            "Relie ou désactive le module {} avant l’export.",
                            e.slot.file
                        )
                    })?;
                Ok((e.slot.clone(), host.path.clone()))
            })
            .collect()
    }
    fn find(&self, id: u32) -> Result<usize, String> {
        self.slots
            .iter()
            .position(|e| e.slot.id == id)
            .ok_or("Module introuvable.".into())
    }
    pub fn command(
        &mut self,
        out: &Output,
        p: &Project,
        msg: &Value,
        path: Option<PathBuf>,
    ) -> Result<Value, String> {
        let key = msg["type"].as_str().unwrap_or("");
        let id = msg["id"].as_u64().unwrap_or_default() as u32;
        if key == "pluginCancel" {
            self.loading = None;
            return Ok(self.view());
        }
        if key == "pluginAdd" || key == "pluginLink" {
            if self.loading.is_some() {
                return Err("Chargement déjà en cours.".into());
            }
            let link = key == "pluginLink";
            let (bus, instrument) = if link {
                let slot = &self.slots[self.find(id)?].slot;
                (slot.bus, slot.instrument)
            } else {
                (
                    msg["bus"].as_u64().ok_or("Choisis une piste.")? as u32,
                    msg["instrument"] == true,
                )
            };
            if bus != 0 && !p.tracks.iter().any(|t| t.uid == bus) {
                return Err("Piste introuvable.".into());
            }
            if instrument && bus == 0 {
                return Err("Un instrument doit être affecté à une piste.".into());
            }
            if !link && self.slots.len() >= 16 {
                return Err("Limite de 16 modules.".into());
            }
            if !link
                && instrument
                && self
                    .slots
                    .iter()
                    .any(|e| e.slot.bus == bus && e.slot.instrument)
            {
                return Err("Retire d’abord l’instrument de cette piste.".into());
            }
            let Some(path) = path else {
                return Ok(self.view());
            };
            let ext = path.extension().unwrap_or_default();
            if !(ext.eq_ignore_ascii_case("vst3") || ext.eq_ignore_ascii_case("clap")) {
                return Err("Choisis un fichier .vst3 ou .clap.".into());
            }
            let (tx, result) = mpsc::channel();
            self.loading = Some(Pending {
                id: link.then_some(id),
                bus,
                instrument,
                result,
            });
            std::thread::spawn(move || {
                let _ = tx.send(Host::open(&path, instrument));
            });
            return Ok(self.view());
        }
        let idx = self.find(id)?;
        match key {
            "pluginEdit" => {
                let host = self.slots[idx]
                    .host
                    .as_ref()
                    .ok_or("Relie le module pour afficher son éditeur.")?;
                host.show();
                return Ok(Value::Null);
            }
            "pluginMove" => {
                let bus = self.slots[idx].slot.bus;
                if self.slots[idx].slot.instrument {
                    return Err("L’instrument est en tête de chaîne.".into());
                }
                let same =
                    |i: &usize| self.slots[*i].slot.bus == bus && !self.slots[*i].slot.instrument;
                let other = if msg["direction"] == -1 {
                    (0..idx).rev().find(same)
                } else {
                    (idx + 1..self.slots.len()).find(same)
                };
                if let Some(to) = other {
                    self.slots.swap(idx, to);
                }
            }
            "pluginRemove" => {
                self.slots.remove(idx);
                if self.loading.as_ref().is_some_and(|j| j.id == Some(id)) {
                    self.loading = None;
                }
            }
            "pluginSet" => {
                let entry = &mut self.slots[idx].slot;
                entry.mix = msg["mix"].as_u64().unwrap_or(entry.mix.into()).min(100) as u8;
                entry.enabled = msg["enabled"].as_bool().unwrap_or(entry.enabled);
            }
            "pluginParam" => {
                let param = msg["param"].as_u64().ok_or("Paramètre absent.")? as u32;
                let mut slots = self.saved();
                let a = slots[idx]
                    .params
                    .iter_mut()
                    .find(|x| x.id == param)
                    .ok_or("Paramètre introuvable.")?;
                a.value = msg["value"].as_f64().ok_or("Valeur non valide.")?;
                a.points = serde_json::from_value::<Vec<Point>>(msg["points"].clone())
                    .map_err(|e| e.to_string())?;
                a.points.sort_by_key(|x| x.step);
                validate_slots(&slots, p)?;
                self.slots[idx].slot = slots.swap_remove(idx);
            }
            _ => return Err("Commande de module inconnue.".into()),
        }
        Ok(self.update(out, true))
    }
    pub fn poll(&mut self, out: &Output) -> Option<Value> {
        if let Some(job) = &self.loading {
            let reply = match job.result.try_recv() {
                Ok(v) => Some(v),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("Chargement interrompu.".into())),
                _ => None,
            };
            if let Some(result) = reply {
                let job = self.loading.take().unwrap();
                let host = match result {
                    Ok(h) => h,
                    Err(e) => return Some(self.error(e)),
                };
                let file = host
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let name = if host.name.is_empty() {
                    file.clone()
                } else {
                    host.name.clone()
                };
                if let Some(id) = job.id {
                    let Ok(idx) = self.find(id) else {
                        return Some(self.error("Module retiré."));
                    };
                    let entry = &mut self.slots[idx];
                    if entry.slot.name != name
                        && !(entry.slot.name == entry.slot.file
                            && entry.slot.file.eq_ignore_ascii_case(&file))
                    {
                        return Some(
                            self.error("Ce fichier ne correspond pas au module enregistré."),
                        );
                    }
                    let mut params = host.params.clone();
                    for old in &entry.slot.params {
                        if let Some(p) = params.iter_mut().find(|p| p.id == old.id) {
                            p.value = old.value;
                            p.points = old.points.clone();
                        } else if !old.points.is_empty() {
                            return Some(
                                self.error("Le module ne reconnaît pas un paramètre automatisé."),
                            );
                        }
                    }
                    entry.slot.file = file;
                    entry.slot.name = name;
                    entry.slot.params = params;
                    entry.host = Some(host);
                } else {
                    let id = (1..=17).find(|&i| self.find(i).is_err()).unwrap();
                    let slot = Slot {
                        id,
                        bus: job.bus,
                        instrument: job.instrument,
                        file,
                        name,
                        mix: 100,
                        enabled: true,
                        params: host.params.clone(),
                    };
                    let entry = Entry {
                        slot,
                        host: Some(host),
                    };
                    if job.instrument {
                        let position = self
                            .slots
                            .iter()
                            .position(|x| x.slot.bus == job.bus)
                            .unwrap_or(self.slots.len());
                        self.slots.insert(position, entry);
                    } else {
                        self.slots.push(entry);
                    }
                }
                return Some(self.update(out, true));
            }
        }
        let mut changed = false;
        let mut failure = None;
        for entry in &mut self.slots {
            let Some(host) = &entry.host else {
                continue;
            };
            if host.failed.load(Relaxed) {
                entry.host = None;
                failure = Some(format!(
                    "{} interrompu. Lecture sans ce module.",
                    entry.slot.name
                ));
                continue;
            }
            if let Some(error) = host.errors.lock().unwrap().take() {
                failure = Some(error);
            }
            for (id, value) in host.take_changes() {
                if let Some(p) = entry
                    .slot
                    .params
                    .iter_mut()
                    .find(|p| p.id == id && p.points.is_empty())
                {
                    if (p.value - value).abs() > 1e-7 {
                        p.value = value;
                        changed = true;
                    }
                }
            }
        }
        if let Some(e) = failure {
            let mut v = self.update(out, changed);
            v["error"] = json!(e);
            return Some(v);
        }
        if changed {
            let mut v = self.view();
            v["changed"] = json!(true);
            return Some(v);
        }
        None
    }
}
