use super::*;
use crate::{
    files,
    model::{Parameter, Session, Track},
};
use std::time::{Duration, Instant};

const LEAD: u32 = 41;
const PAD: u32 = 92;

// Keep the most recent Router alive just as the audio thread would. Dropping
// it on receipt would disconnect the node-update channel on the next edit.
struct Bench {
    rack: Rack,
    project: Project,
    output: Output,
    commands: Receiver<Command>,
    router: Option<Box<Router>>,
}

impl Bench {
    fn new() -> Self {
        let track = |uid| Track {
            audio: Default::default(),
            uid,
            name: format!("Piste {uid}"),
            instrument: "keys".into(),
            volume: 0.8,
            pan: 0.,
            mute: false,
            solo: false,
            notes: vec![],
        };
        let (tx, commands) = mpsc::channel();
        let (_, events) = mpsc::channel();
        Self {
            rack: Rack::default(),
            project: Project {
                mix: Default::default(),
                mastering: Default::default(),
                bars: 2,
                bpm: 120.,
                master: 1.,
                tracks: vec![track(LEAD), track(PAD)],
            },
            output: Output {
                tx,
                events,
                meter: Default::default(),
            },
            commands,
            router: None,
        }
    }

    fn receive(&mut self) {
        for cmd in self.commands.try_iter() {
            let Command::Router(router) = cmd else {
                panic!("Unexpected audio command")
            };
            self.router = router.live_mode().then_some(router);
        }
    }

    fn restore(&mut self, slots: Vec<Slot>) {
        self.rack.reset(&self.output, slots);
        assert!(matches!(
            self.commands.try_recv(),
            Ok(Command::Router(router)) if !router.live_mode()
        ));
        self.router = None;
        assert!(self.commands.try_recv().is_err());
        let view = self.rack.view();
        assert_eq!(view["loading"], false);
        assert!(view["slots"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["connected"] == false));
        assert!(self.rack.poll(&self.output).is_none());
    }

    fn edit(&mut self, msg: Value) {
        let response = self
            .rack
            .command(&self.output, &self.project, &msg, None)
            .unwrap();
        assert!(response.get("error").is_none(), "{response}");
        assert_eq!(response["changed"], true);
        self.receive();
    }

    fn reject(&mut self, msg: Value) {
        let before = self.rack.view();
        assert!(
            self.rack
                .command(&self.output, &self.project, &msg, None)
                .is_err(),
            "{msg}"
        );
        assert_eq!(self.rack.view(), before);
        assert!(self.commands.try_recv().is_err());
    }

    fn ids(&self) -> Vec<u32> {
        self.rack.saved().iter().map(|s| s.id).collect()
    }

    fn roundtrip(&mut self) {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "fluent-rack-{}-{}.fluent",
            std::process::id(),
            NEXT.fetch_add(1, Relaxed)
        ));
        let slots = self.rack.saved();
        files::save(&path, &self.project, None, slots.clone()).unwrap();
        let bytes = files::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let doc = files::parse(&bytes).unwrap();
        assert_eq!(doc.version, 3);
        assert_eq!(doc.project, self.project);
        assert_eq!(json!(doc.slots), json!(slots));
        let serialized: Value = serde_json::from_slice(&bytes).unwrap();
        for s in serialized["slots"].as_array().unwrap() {
            assert!(s.get("connected").is_none() && s.get("path").is_none());
            assert!(!s["file"].as_str().unwrap().contains(['/', '\\', ':']));
        }
        self.project = doc.project;
        self.restore(doc.slots);
        assert_eq!(json!(self.rack.saved()), json!(slots));
    }

    // Called only by the explicitly ignored x64 fixture tests below.
    fn load(&mut self, msg: Value, file: &str) -> Value {
        let path = std::env::current_dir().unwrap().join("target").join(file);
        assert!(
            path.is_absolute() && path.is_file(),
            "Missing fixture {}",
            path.display()
        );
        let loading = self
            .rack
            .command(&self.output, &self.project, &msg, Some(path))
            .unwrap();
        assert_eq!(loading["loading"], true);
        assert!(self.rack.export(false).is_err());
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(result) = self.rack.poll(&self.output) {
                self.receive();
                if result["loading"] == false {
                    return result;
                }
            }
            assert!(
                Instant::now() < deadline,
                "Timeout waiting for {file} after {msg}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn connect(&mut self, msg: Value, file: &str) {
        let result = self.load(msg, file);
        assert!(result.get("error").is_none(), "{result}");
        assert_eq!(result["changed"], true);
        assert!(self.router.is_some());
    }
}

fn slot(id: u32, bus: u32, instrument: bool) -> Slot {
    Slot {
        id,
        bus,
        instrument,
        file: "test.vst3".into(),
        name: format!("Module {id}"),
        mix: 100,
        enabled: true,
        params: vec![Parameter {
            id: 7,
            name: "Gain".into(),
            value: 0.5,
            points: vec![],
        }],
    }
}

fn curve(id: u32) -> Value {
    json!({"type":"pluginParam","id":id,"param":7,"value":0.375,
           "points":[{"step":12,"value":0.75},{"step":4,"value":0.25}]})
}

#[test]
fn restored_rack_never_executes_saved_names_and_requires_bypass_for_export() {
    let mut b = Bench::new();
    b.restore(vec![slot(1, LEAD, true), slot(2, 0, false)]);
    b.edit(curve(1));
    b.edit(json!({"type":"pluginSet","id":2,"enabled":false,"mix":37}));
    b.roundtrip();
    assert!(b.rack.export(false).is_err());
    b.reject(json!({"type":"pluginEdit","id":1}));
    b.edit(json!({"type":"pluginSet","id":1,"mix":0}));
    assert!(b.rack.export(false).unwrap().is_empty());
    b.edit(json!({"type":"pluginSet","id":2,"enabled":true}));
    assert_eq!(b.rack.saved()[1].wet(), 0.37);
    assert!(b.rack.export(false).is_err());
    assert!(b.router.is_none());
}

#[test]
fn automation_is_sorted_interpolated_and_rejected_atomically() {
    let mut b = Bench::new();
    b.restore(vec![slot(5, LEAD, false)]);
    b.edit(curve(5));
    let p = &b.rack.saved()[0].params[0];
    assert_eq!(p.value, 0.375);
    assert_eq!(p.at(0.), 0.25);
    assert_eq!(p.at(8.), 0.5);
    assert_eq!(p.at(20.), 0.75);
    for (field, bad) in [
        ("param", json!(99)),
        ("value", json!(-0.2)),
        ("value", json!(1.1)),
        (
            "points",
            json!([{"step":5,"value":0.1},{"step":5,"value":0.4}]),
        ),
        ("points", json!([{"step":1024,"value":0.7}])),
        ("points", json!([{"step":4,"value":1.2}])),
    ] {
        let mut msg = curve(5);
        msg[field] = bad;
        b.reject(msg);
    }
    b.edit(json!({"type":"pluginParam","id":5,"param":7,"value":0.125,"points":[]}));
    assert_eq!(b.rack.saved()[0].params[0].at(8.), 0.125);
}

#[test]
fn move_stays_on_its_bus_and_deleting_a_track_preserves_master() {
    let mut b = Bench::new();
    b.restore(vec![
        slot(1, LEAD, true),
        slot(2, LEAD, false),
        slot(3, PAD, false),
        slot(4, 0, false),
        slot(5, LEAD, false),
    ]);
    b.reject(json!({"type":"pluginMove","id":1,"direction":1}));
    b.reject(json!({"type":"pluginAdd","bus":LEAD,"instrument":true}));
    b.reject(json!({"type":"pluginAdd","bus":0,"instrument":true}));
    b.reject(json!({"type":"pluginAdd","bus":999}));
    b.edit(json!({"type":"pluginMove","id":5,"direction":-1}));
    assert_eq!(b.ids(), [1, 5, 3, 4, 2]);
    b.edit(json!({"type":"pluginMove","id":5,"direction":1}));
    assert_eq!(b.ids(), [1, 2, 3, 4, 5]);
    b.project.tracks.reverse();
    assert!(b.rack.reconcile(&b.output, &b.project).is_none());
    b.project.tracks.retain(|t| t.uid != LEAD);
    let response = b.rack.reconcile(&b.output, &b.project).unwrap();
    assert_eq!(response["changed"], true);
    b.receive();
    assert_eq!(b.ids(), [3, 4]);
    b.edit(json!({"type":"pluginRemove","id":3}));
    b.reject(json!({"type":"pluginRemove","id":3}));
    assert_eq!(b.ids(), [4]);
}

#[test]
fn cancelling_an_inflight_connection_discards_late_replies() {
    let mut b = Bench::new();
    b.restore(vec![slot(2, LEAD, false)]);
    for action in ["pluginCancel", "pluginRemove", "deleteTrack"] {
        let (tx, result) = mpsc::channel();
        let link = action != "deleteTrack";
        b.rack.loading = Some(Pending {
            id: link.then_some(2),
            bus: LEAD,
            instrument: false,
            result,
        });
        assert!(b.rack.export(false).is_err());
        b.reject(json!({"type":"pluginAdd","bus":PAD}));
        if link {
            b.rack
                .command(&b.output, &b.project, &json!({"type":action,"id":2}), None)
                .unwrap();
        } else {
            b.project.tracks.retain(|t| t.uid != LEAD);
            assert!(b.rack.reconcile(&b.output, &b.project).is_some());
        }
        b.receive();
        assert!(tx.send(Err("late reply".into())).is_err());
        assert_eq!(b.rack.view()["loading"], false);
        assert!(b.rack.poll(&b.output).is_none());
    }
    assert!(b.rack.saved().is_empty());
}

#[test]
fn parse_rejects_executable_paths_invalid_buses_and_duplicate_instruments() {
    let session = Session {
        version: 2,
        project: Bench::new().project,
        font: None,
        effect: None,
        slots: vec![slot(1, LEAD, true), slot(2, LEAD, false)],
    };
    for (field, value) in [
        ("file", json!(r"C:\plugins\test.vst3")),
        ("file", json!("../test.clap")),
        ("bus", json!(999)),
        ("id", json!(1)),
        ("instrument", json!(true)),
    ] {
        let mut doc = json!(session);
        doc["slots"][1][field] = value;
        assert!(files::parse(&serde_json::to_vec(&doc).unwrap()).is_err());
    }
}

#[test]
#[ignore = "Requires the x64 bridge and the two local test DLLs"]
fn x64_fixtures_add_reorder_save_relink_bypass_and_remove() {
    let mut b = Bench::new();
    let add = |instrument| json!({"type":"pluginAdd","bus":LEAD,"instrument":instrument});
    b.connect(add(false), "test.vst3");
    b.connect(add(false), "test.clap");
    b.connect(add(true), "test.vst3");
    // Adding the instrument last must still place it ahead of both effects.
    assert_eq!(b.ids(), [3, 1, 2]);
    assert!(b.rack.saved()[0].instrument);
    b.reject(add(true));
    b.edit(json!({"type":"pluginMove","id":2,"direction":-1}));
    assert_eq!(b.ids(), [3, 2, 1]);
    b.edit(curve(1));
    b.edit(json!({"type":"pluginSet","id":2,"mix":60,"enabled":false}));
    let saved = b.rack.saved();
    let export = b.rack.export(false).unwrap();
    assert_eq!(export.iter().map(|(s, _)| s.id).collect::<Vec<_>>(), [3, 1]);
    assert!(export.iter().all(|(_, p)| p.is_absolute()));
    b.roundtrip();
    assert!(b.rack.export(false).is_err());
    let link = |id| json!({"type":"pluginLink","id":id});
    let wrong = b.load(link(1), "test.clap");
    assert!(wrong["error"].is_string());
    assert!(b.router.is_none());
    assert_eq!(json!(b.rack.saved()), json!(saved));
    b.connect(link(1), "test.vst3");
    assert!(b.rack.export(false).is_err());
    b.connect(link(3), "test.vst3");
    assert_eq!(b.rack.export(false).unwrap().len(), 2);
    b.connect(link(2), "test.clap");
    assert_eq!(json!(b.rack.saved()), json!(saved));
    b.edit(json!({"type":"pluginSet","id":2,"enabled":true}));
    let export = b.rack.export(false).unwrap();
    assert_eq!(export[1].0.wet(), 0.6);
    assert_eq!(
        export[2]
            .0
            .params
            .iter()
            .find(|p| p.id == 7)
            .unwrap()
            .at(8.),
        0.5
    );
    b.edit(json!({"type":"pluginRemove","id":3}));
    assert_eq!(b.ids(), [2, 1]);
    b.project.tracks.retain(|t| t.uid != LEAD);
    b.rack.reconcile(&b.output, &b.project).unwrap();
    b.receive();
    assert!(b.router.is_none());
    assert!(b.rack.saved().is_empty());
}

#[test]
#[ignore = "Requires the x64 bridge and the local CLAP test DLL"]
fn x64_fixtures_failed_instrument_can_be_reconnected_without_losing_automation() {
    let mut b = Bench::new();
    b.connect(
        json!({"type":"pluginAdd","bus":PAD,"instrument":true}),
        "test.clap",
    );
    b.edit(curve(1));
    let before = b.rack.saved();
    b.rack.slots[0]
        .host
        .as_ref()
        .unwrap()
        .failed
        .store(true, Relaxed);
    assert!(b.rack.export(false).is_err());
    let interrupted = b.rack.poll(&b.output).unwrap();
    assert!(interrupted["error"].is_string());
    assert_eq!(interrupted["slots"][0]["connected"], false);
    b.receive();
    assert!(b.router.is_none());
    b.connect(json!({"type":"pluginLink","id":1}), "test.clap");
    assert_eq!(json!(b.rack.saved()), json!(before));
    assert_eq!(b.rack.export(false).unwrap().len(), 1);
}
