//! CLAP 1.x stereo instruments and effects for the single-threaded bridge.
//! ABI: https://github.com/free-audio/clap/tree/main/include/clap (1.2.11)
//! The caller retains the loaded Library until the effect is dropped.

use super::{Effect, Event, Library, Param};
use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

// CLAP_ABI is __cdecl on Windows. Nullable callbacks allow rejecting missing
// methods before calling them, even on a partially implemented plugin.
type Text = *const c_char;
type Handle = *const Plugin;
type Action = unsafe extern "C" fn(Handle);
type Request = unsafe extern "C" fn(*const Host);

#[repr(C)]
struct Entry {
    version: [u32; 3],
    init: Option<unsafe extern "C" fn(Text) -> bool>,
    deinit: Option<unsafe extern "C" fn()>,
    get_factory: Option<unsafe extern "C" fn(Text) -> *const c_void>,
}

#[repr(C)]
struct Factory {
    count: Option<unsafe extern "C" fn(*const Factory) -> u32>,
    descriptor: Option<unsafe extern "C" fn(*const Factory, u32) -> *const Descriptor>,
    create: Option<unsafe extern "C" fn(*const Factory, *const Host, Text) -> Handle>,
}

#[repr(C)]
struct Descriptor {
    version: [u32; 3],
    id: Text,
    name: Text,
    vendor: Text,
    url: Text,
    manual_url: Text,
    support_url: Text,
    plugin_version: Text,
    description: Text,
    features: *const Text,
}

#[repr(C)]
struct Host {
    version: [u32; 3],
    data: *mut c_void,
    name: Text,
    vendor: Text,
    url: Text,
    host_version: Text,
    extension: unsafe extern "C" fn(*const Host, Text) -> *const c_void,
    request_restart: Request,
    request_process: Request,
    request_callback: Request,
}

#[repr(C)]
struct Plugin {
    descriptor: *const Descriptor,
    data: *mut c_void,
    init: Option<unsafe extern "C" fn(Handle) -> bool>,
    destroy: Option<Action>,
    activate: Option<unsafe extern "C" fn(Handle, f64, u32, u32) -> bool>,
    deactivate: Option<Action>,
    start: Option<unsafe extern "C" fn(Handle) -> bool>,
    stop: Option<Action>,
    reset: Option<Action>,
    process: Option<unsafe extern "C" fn(Handle, *const Process) -> i32>,
    extension: Option<unsafe extern "C" fn(Handle, Text) -> *const c_void>,
    on_main_thread: Option<Action>,
}

#[repr(C)]
struct Ports {
    count: Option<unsafe extern "C" fn(Handle, bool) -> u32>,
    get: Option<unsafe extern "C" fn(Handle, u32, bool, *mut PortInfo) -> bool>,
}

#[repr(C)]
struct PortInfo {
    id: u32,
    name: [c_char; 256],
    flags: u32,
    channels: u32,
    port_type: Text,
    in_place_pair: u32,
}

#[repr(C)]
struct NotePorts {
    count: Option<unsafe extern "C" fn(Handle, bool) -> u32>,
    get: Option<unsafe extern "C" fn(Handle, u32, bool, *mut NotePortInfo) -> bool>,
}

#[repr(C)]
struct NotePortInfo {
    id: u32,
    supported: u32,
    preferred: u32,
    name: [u8; 256],
}

#[repr(C)]
struct Params {
    count: Option<unsafe extern "C" fn(Handle) -> u32>,
    info: Option<unsafe extern "C" fn(Handle, u32, *mut ParamInfo) -> bool>,
    value: Option<unsafe extern "C" fn(Handle, u32, *mut f64) -> bool>,
    value_to_text: *const c_void,
    text_to_value: *const c_void,
    flush: Option<unsafe extern "C" fn(Handle, *const InputEvents, *const OutputEvents)>,
}

#[repr(C)]
struct ParamInfo {
    id: u32,
    flags: u32,
    cookie: *mut c_void,
    name: [u8; 256],
    module: [u8; 1024],
    min: f64,
    max: f64,
    default: f64,
}

#[repr(C)]
struct Window {
    api: Text,
    hwnd: *mut c_void,
}

#[repr(C)]
struct Gui {
    supported: Option<unsafe extern "C" fn(Handle, Text, bool) -> bool>,
    preferred: *const c_void,
    create: Option<unsafe extern "C" fn(Handle, Text, bool) -> bool>,
    destroy: Option<Action>,
    set_scale: *const c_void,
    size: Option<unsafe extern "C" fn(Handle, *mut u32, *mut u32) -> bool>,
    can_resize: *const c_void,
    hints: *const c_void,
    adjust_size: *const c_void,
    set_size: *const c_void,
    set_parent: Option<unsafe extern "C" fn(Handle, *const Window) -> bool>,
    set_transient: *const c_void,
    suggest_title: *const c_void,
    show: Option<unsafe extern "C" fn(Handle) -> bool>,
    hide: Option<unsafe extern "C" fn(Handle) -> bool>,
}

// Fixed-width C types from events.h. Event pointers borrow these packets
// until process() returns. Only the core event space (0) is negotiated.
#[repr(C)]
struct Header {
    size: u32,
    time: u32,
    space: u16,
    kind: u16,
    flags: u32,
}

impl Header {
    fn new<T>(time: u32, kind: u16) -> Self {
        Self {
            size: std::mem::size_of::<T>() as u32,
            time,
            space: 0,
            kind,
            flags: 0,
        }
    }
}

#[repr(C)]
struct Note {
    header: Header,
    note_id: i32,
    port: i16,
    channel: i16,
    key: i16,
    velocity: f64,
}

#[repr(C)]
struct Midi {
    header: Header,
    port: u16,
    bytes: [u8; 3],
}

#[repr(C)]
struct Value {
    header: Header,
    id: u32,
    cookie: *mut c_void,
    note_id: i32,
    port: i16,
    channel: i16,
    key: i16,
    value: f64,
}

enum Packet {
    Note(Note),
    Midi(Midi),
    Value(Value),
}

impl Packet {
    fn header(&self) -> &Header {
        match self {
            Self::Note(n) => &n.header,
            Self::Midi(m) => &m.header,
            Self::Value(v) => &v.header,
        }
    }
}

#[repr(C)]
struct Buffer {
    data32: *mut *mut f32,
    data64: *mut *mut f64,
    channels: u32,
    latency: u32,
    constant_mask: u64,
}

impl Buffer {
    fn stereo(ptrs: &mut [*mut f32; 2]) -> Self {
        Self {
            data32: ptrs.as_mut_ptr(),
            data64: null_mut(),
            channels: 2,
            latency: 0,
            constant_mask: 0,
        }
    }
}

#[repr(C)]
struct InputEvents {
    context: *mut c_void,
    size: unsafe extern "C" fn(*const Self) -> u32,
    get: unsafe extern "C" fn(*const Self, u32) -> *const Header,
}

#[repr(C)]
struct OutputEvents {
    context: *mut c_void,
    try_push: unsafe extern "C" fn(*const Self, *const Header) -> bool,
}

#[repr(C)]
struct Process {
    steady_time: i64,
    frames: u32,
    transport: *const c_void,
    inputs: *const Buffer,
    outputs: *mut Buffer,
    input_count: u32,
    output_count: u32,
    in_events: *const InputEvents,
    out_events: *const OutputEvents,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    use std::mem::size_of;
    assert!(size_of::<Entry>() == 40);
    assert!(size_of::<Descriptor>() == 88);
    assert!(size_of::<Plugin>() == 96);
    assert!(size_of::<Host>() == 88);
    assert!(size_of::<PortInfo>() == 288);
    assert!(size_of::<NotePortInfo>() == 268);
    assert!(size_of::<ParamInfo>() == 1320);
    assert!(size_of::<Gui>() == 120);
    assert!(size_of::<Window>() == 16);
    assert!(size_of::<Header>() == 16);
    assert!(size_of::<Note>() == 40);
    assert!(size_of::<Midi>() == 24);
    assert!(size_of::<Value>() == 56);
    assert!(size_of::<Buffer>() == 32);
    assert!(size_of::<Process>() == 64);
};

struct Parameter {
    id: u32,
    name: String,
    min: f64,
    range: f64,
    stepped: bool,
    current: f64,
    changed: bool,
}

impl Parameter {
    fn normalize(&self, x: f64) -> f64 {
        ((x - self.min) / self.range).clamp(0.0, 1.0)
    }

    fn plain(&self, normalized: f64) -> f64 {
        let value = self.min + normalized * self.range;
        if self.stepped {
            value.round()
        } else {
            value
        }
    }
}

unsafe extern "C" fn event_count(list: *const InputEvents) -> u32 {
    (*(*list).context.cast::<Vec<Packet>>()).len() as u32
}

unsafe extern "C" fn event_get(list: *const InputEvents, index: u32) -> *const Header {
    let packets = &*(*list).context.cast::<Vec<Packet>>();
    packets.get(index as usize).map_or(null(), |p| p.header())
}

unsafe extern "C" fn push_event(list: *const OutputEvents, event: *const Header) -> bool {
    let Some(header) = event.as_ref() else {
        return false;
    };
    if header.space != 0 {
        return false;
    }
    match header.kind {
        5 if header.size as usize >= std::mem::size_of::<Value>() => {
            let v = &*event.cast::<Value>();
            if !v.value.is_finite() || (v.note_id, v.port, v.channel, v.key) != (-1, -1, -1, -1) {
                return false;
            }
            let params = &mut *(*list).context.cast::<Vec<Parameter>>();
            if let Some(p) = params.iter_mut().find(|p| p.id == v.id) {
                p.current = p.normalize(v.value);
                p.changed = true;
                return true;
            }
            false
        }
        3 | 7 | 8 => true, // note end, gesture begin/end
        _ => false,
    }
}

#[repr(C)]
struct HostParams {
    rescan: unsafe extern "C" fn(*const Host, u32),
    clear: extern "C" fn(*const Host, u32, u32),
    request_flush: Request,
}

#[repr(C)]
struct HostNotePorts {
    dialects: extern "C" fn(*const Host) -> u32,
    rescan: unsafe extern "C" fn(*const Host, u32),
}

unsafe extern "C" fn rescan(host: *const Host, flags: u32) {
    (*(*host).data.cast::<Requests>())
        .rescan
        .fetch_or(flags, Ordering::Release);
    if flags & 8 != 0 {
        request_restart(host);
    } // CLAP_PARAM_RESCAN_ALL
}
extern "C" fn clear(_: *const Host, _: u32, _: u32) {} // No host modulation links.
unsafe extern "C" fn request_flush(host: *const Host) {
    (*(*host).data.cast::<Requests>())
        .flush
        .store(true, Ordering::Release);
}
extern "C" fn dialects(_: *const Host) -> u32 {
    1 | 2
} // CLAP + MIDI 1.0
unsafe extern "C" fn rescan_ports(host: *const Host, _: u32) {
    request_restart(host);
}

unsafe extern "C" fn host_extension(_: *const Host, name: Text) -> *const c_void {
    static PARAMS: HostParams = HostParams {
        rescan,
        clear,
        request_flush,
    };
    static NOTES: HostNotePorts = HostNotePorts {
        dialects,
        rescan: rescan_ports,
    };
    if name.is_null() {
        return null();
    }
    match CStr::from_ptr(name).to_bytes() {
        b"clap.params" => std::ptr::from_ref(&PARAMS).cast(),
        b"clap.note-ports" => std::ptr::from_ref(&NOTES).cast(),
        _ => null(),
    }
}
extern "C" fn request_process(_: *const Host) {} // Every incoming block is processed.

#[derive(Default)]
struct Requests {
    restart: AtomicBool,
    callback: AtomicBool,
    rescan: AtomicU32,
    flush: AtomicBool,
}

// These callbacks may run concurrently. They merely post work to the bridge
// thread, which handles it between blocks, outside the plugin process call.
unsafe extern "C" fn request_restart(host: *const Host) {
    (*(*host).data.cast::<Requests>())
        .restart
        .store(true, Ordering::Release);
}

unsafe extern "C" fn request_callback(host: *const Host) {
    (*(*host).data.cast::<Requests>())
        .callback
        .store(true, Ordering::Release);
}

struct Session(unsafe extern "C" fn());

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { (self.0)() };
    }
}

struct Instance {
    plugin: Handle,
    // Both addresses must remain stable from factory.create through destroy.
    _host: Rc<Host>,
    requests: Arc<Requests>,
    active: bool,
    processing: bool,
    instrument: bool,
    inputs: u32,
    note_port: Option<(u16, bool)>, // port index, native CLAP instead of MIDI 1.0
    params: *const Params,
    controls: Vec<Parameter>,
    gui: *const Gui,
}

impl Instance {
    unsafe fn create(factory: &Factory, id: Text, instrument: bool) -> Result<Self, String> {
        let requests = Arc::<Requests>::default();
        let host = Rc::new(Host {
            version: [1, 2, 11],
            data: Arc::as_ptr(&requests).cast_mut().cast(),
            name: c"Fluent Music".as_ptr(),
            vendor: c"Fluent Music".as_ptr(),
            url: c"".as_ptr(),
            host_version: c"0.3.0".as_ptr(),
            extension: host_extension,
            request_restart,
            request_process,
            request_callback,
        });
        let create = factory.create.ok_or("Fabrique CLAP incomplète.")?;
        let plugin = create(factory, Rc::as_ptr(&host), id);
        let p = plugin.as_ref().ok_or("Création CLAP refusée.")?;
        let instance = Self {
            plugin,
            _host: host,
            requests,
            active: false,
            processing: false,
            instrument,
            inputs: 0,
            note_port: None,
            params: null(),
            controls: vec![],
            gui: null(),
        };
        if p.destroy.is_none()
            || p.deactivate.is_none()
            || p.stop.is_none()
            || p.process.is_none()
            || p.on_main_thread.is_none()
        {
            return Err("Interface de traitement CLAP incomplète.".into());
        }
        if !p.init.ok_or("Initialisation CLAP absente.")?(plugin) {
            return Err("Initialisation CLAP refusée.".into());
        }
        Ok(instance)
    }

    unsafe fn note_input(&self) -> Option<(u16, bool)> {
        let p = self.plugin;
        let ports = (*p).extension?(p, c"clap.note-ports".as_ptr())
            .cast::<NotePorts>()
            .as_ref()?;
        for i in 0..ports.count?(p, true).min(256) {
            let mut info: NotePortInfo = std::mem::zeroed();
            if ports.get?(p, i, true, &mut info) && info.supported & 3 != 0 {
                let native = info.supported & 1 != 0 && info.preferred & info.supported & 2 == 0;
                return Some((i as u16, native));
            }
        }
        None
    }

    unsafe fn scan_params(&mut self) {
        let old = std::mem::take(&mut self.controls);
        let Some(api) = self.params.as_ref() else {
            return;
        };
        let (Some(count), Some(info), Some(value)) = (api.count, api.info, api.value) else {
            return;
        };
        for i in 0..count(self.plugin).min(4096) {
            let mut meta: ParamInfo = std::mem::zeroed();
            if !info(self.plugin, i, &mut meta)
                || meta.id == u32::MAX
                || meta.flags & (4 | 8) != 0
                || !(meta.max - meta.min).is_finite()
                || meta.max <= meta.min
            {
                continue;
            }
            let mut x = meta.default;
            if !value(self.plugin, meta.id, &mut x) || !x.is_finite() {
                continue;
            }
            let len = meta
                .name
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(meta.name.len());
            let name = String::from_utf8_lossy(&meta.name[..len]).into_owned();
            let mut ctl = Parameter {
                id: meta.id,
                name,
                min: meta.min,
                range: meta.max - meta.min,
                stepped: meta.flags & 1 != 0,
                current: 0.0,
                changed: false,
            };
            ctl.current = ctl.normalize(x);
            if let Some(prev) = old.iter().find(|p| p.id == meta.id) {
                ctl.changed = prev.changed || prev.current != ctl.current;
            }
            self.controls.push(ctl);
        }
    }

    unsafe fn read_values(&mut self, notify: bool) {
        let Some(value) = self.params.as_ref().and_then(|p| p.value) else {
            return;
        };
        for p in &mut self.controls {
            let mut x = 0.0;
            if value(self.plugin, p.id, &mut x) && x.is_finite() {
                let current = p.normalize(x);
                p.changed |= notify && p.current != current;
                p.current = current;
            }
        }
    }

    unsafe fn close_gui(&mut self) {
        if let Some(gui) = std::mem::replace(&mut self.gui, null()).as_ref() {
            if let Some(hide) = gui.hide {
                hide(self.plugin);
            }
            gui.destroy.unwrap()(self.plugin);
        }
    }

    unsafe fn open_gui(&mut self, parent: *mut c_void) -> Result<(u32, u32), String> {
        self.close_gui();
        if parent.is_null() {
            return Err("Fenêtre parente CLAP absente.".into());
        }
        let p = self.plugin;
        let gui = (*p).extension.unwrap()(p, c"clap.gui".as_ptr())
            .cast::<Gui>()
            .as_ref()
            .ok_or("Ce module CLAP ne fournit pas d’éditeur graphique.")?;
        let (Some(supported), Some(create), Some(_), Some(size), Some(set_parent), Some(show)) = (
            gui.supported,
            gui.create,
            gui.destroy,
            gui.size,
            gui.set_parent,
            gui.show,
        ) else {
            return Err("Interface graphique CLAP incomplète.".into());
        };
        let window = Window {
            api: c"win32".as_ptr(),
            hwnd: parent,
        };
        if !supported(p, window.api, false) || !create(p, window.api, false) {
            return Err("Éditeur CLAP Win32 intégré indisponible.".into());
        }
        self.gui = gui;
        let (mut width, mut height) = (0, 0);
        if !size(p, &mut width, &mut height)
            || !(1..=16384).contains(&width)
            || !(1..=16384).contains(&height)
            || !set_parent(p, &window)
            || !show(p)
        {
            self.close_gui();
            return Err("Ouverture de l’éditeur CLAP impossible.".into());
        }
        Ok((width, height))
    }

    unsafe fn start(&mut self, rate: u32, max: u32) -> Result<(), String> {
        let p = &*self.plugin;
        // Inspect only while deactivated. The bridge has no auxiliary buses.
        let ext = p.extension.ok_or("Extensions CLAP absentes.")?;
        let ports = ext(p, c"clap.audio-ports".as_ptr())
            .cast::<Ports>()
            .as_ref()
            .ok_or("Aucun port audio CLAP.")?;
        let count = ports.count.ok_or("Comptage des ports CLAP absent.")?;
        let get = ports.get.ok_or("Description des ports CLAP absente.")?;
        self.inputs = count(p, true);
        for input in [true, false] {
            if input && self.instrument && self.inputs == 0 {
                continue;
            }
            let mut info: PortInfo = std::mem::zeroed();
            if count(p, input) != 1 || !get(p, 0, input, &mut info) || info.channels != 2 {
                return Err(
                    "Configuration de ports CLAP incompatible avec le traitement stéréo.".into(),
                );
            }
            if !info.port_type.is_null() {
                let kind = CStr::from_ptr(info.port_type);
                if !kind.is_empty() && kind != c"stereo" {
                    return Err("Type de port CLAP non stéréo.".into());
                }
            }
        }
        self.note_port = self.note_input();
        if self.instrument && self.note_port.is_none() {
            return Err("Instrument sans port de notes CLAP ou MIDI compatible.".into());
        }
        self.params = ext(p, c"clap.params".as_ptr()).cast();
        self.scan_params();
        self.active = p.activate.ok_or("Activation CLAP absente.")?(p, rate.into(), 1, max);
        if !self.active {
            return Err("Activation CLAP refusée.".into());
        }
        self.processing = p.start.ok_or("Démarrage CLAP absent.")?(p);
        if !self.processing {
            return Err("Démarrage du traitement CLAP refusé.".into());
        }
        Ok(())
    }

    unsafe fn stop(&mut self) {
        let p = &*self.plugin;
        if self.processing {
            p.stop.unwrap()(p);
            self.processing = false;
        }
        if self.active {
            p.deactivate.unwrap()(p);
            self.active = false;
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            self.close_gui();
            self.stop();
            if let Some(destroy) = (*self.plugin).destroy {
                destroy(self.plugin);
            }
        }
    }
}

struct Stereo {
    // Rust drops fields in declaration order: destroy before entry.deinit.
    instance: Instance,
    _session: Session,
    name: String,
    rate: u32,
    clock: i64,
    output: [Vec<f32>; 2],
    packets: Vec<Packet>,
}

impl Stereo {
    fn queue(&mut self, events: &[Event], frames: u32) {
        let packets = &mut self.packets;
        packets.clear();
        for &Event {
            offset,
            kind,
            id,
            value,
        } in events
        {
            if offset >= frames || !value.is_finite() {
                continue;
            }
            let value = value.clamp(0.0, 1.0);
            if kind == 3 {
                if let Some(p) = self.instance.controls.iter_mut().find(|p| p.id == id) {
                    let plain = p.plain(value);
                    p.current = p.normalize(plain);
                    packets.push(Packet::Value(Value {
                        header: Header::new::<Value>(offset, 5),
                        id,
                        // Null cookies are always valid, even across a rescan.
                        cookie: null_mut(),
                        note_id: -1,
                        port: -1,
                        channel: -1,
                        key: -1,
                        value: plain,
                    }));
                }
                continue;
            }
            let Some((port, native)) = self.instance.note_port else {
                continue;
            };
            if kind != 4 && (!matches!(kind, 1 | 2) || id > 127) {
                continue;
            }
            if native {
                let panic = kind == 4;
                packets.push(Packet::Note(Note {
                    header: Header::new::<Note>(offset, if panic { 2 } else { kind as u16 - 1 }),
                    note_id: -1,
                    port: port as i16,
                    channel: if panic { -1 } else { 0 },
                    key: if panic { -1 } else { id as i16 },
                    velocity: value,
                }));
            } else {
                let mut midi = |bytes| {
                    packets.push(Packet::Midi(Midi {
                        header: Header::new::<Midi>(offset, 10),
                        port,
                        bytes,
                    }))
                };
                let v = (127.0 * value).round() as u8;
                match kind {
                    1 => midi([0x90, id as u8, v.max(1)]),
                    2 => midi([0x80, id as u8, v]),
                    _ => {
                        midi([0xb0, 120, 0]);
                        midi([0xb0, 123, 0]);
                    }
                }
            }
        }
        // Stable ordering preserves simultaneous note-off / retrigger sequences.
        if !packets.is_sorted_by_key(|p| p.header().time) {
            packets.sort_by_key(|p| p.header().time);
        }
    }

    fn event_lists(&mut self) -> (InputEvents, OutputEvents) {
        let input = InputEvents {
            context: std::ptr::from_mut(&mut self.packets).cast(),
            size: event_count,
            get: event_get,
        };
        let output = OutputEvents {
            context: std::ptr::from_mut(&mut self.instance.controls).cast(),
            try_push: push_event,
        };
        (input, output)
    }

    unsafe fn callbacks(&mut self) {
        let i = &mut self.instance;
        if i.requests.callback.swap(false, Ordering::AcqRel) {
            (*i.plugin).on_main_thread.unwrap()(i.plugin);
        }
        let flags = i.requests.rescan.swap(0, Ordering::AcqRel);
        if flags & 8 == 0 {
            if flags & 4 != 0 {
                i.scan_params();
            } else if flags & 1 != 0 {
                i.read_values(true);
            }
        }
    }
}

impl Effect for Stereo {
    fn name(&self) -> &str {
        &self.name
    }

    fn parameters(&mut self) -> Vec<Param> {
        unsafe {
            self.instance.read_values(false);
        }
        self.instance
            .controls
            .iter()
            .map(|p| Param {
                id: p.id,
                name: p.name.clone(),
                value: p.current,
            })
            .collect()
    }

    fn editor(&mut self, parent: *mut c_void) -> Result<(u32, u32), String> {
        unsafe { self.instance.open_gui(parent) }
    }

    fn close_editor(&mut self) {
        unsafe { self.instance.close_gui() }
    }

    fn changes(&mut self) -> Vec<(u32, f64)> {
        unsafe {
            self.callbacks();
            // With playback stopped a GUI may still ask us to collect edits.
            if self.instance.requests.flush.swap(false, Ordering::AcqRel) {
                if let Some(flush) = self.instance.params.as_ref().and_then(|p| p.flush) {
                    self.packets.clear();
                    let (input, output) = self.event_lists();
                    flush(self.instance.plugin, &input, &output);
                }
            }
        }
        self.instance
            .controls
            .iter_mut()
            .filter_map(|p| std::mem::take(&mut p.changed).then_some((p.id, p.current)))
            .collect()
    }

    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[Event],
    ) -> Result<(), String> {
        let frames = left.len();
        let max = self.output[0].len();
        if frames == 0 || frames > max || right.len() != frames {
            return Err("Dimensions du bloc CLAP invalides.".into());
        }
        let plugin = self.instance.plugin;
        unsafe {
            self.callbacks();
            let instance = &mut self.instance;
            if instance.requests.restart.swap(false, Ordering::AcqRel) {
                instance.stop();
                instance.start(self.rate, max as u32)?;
            }
        }
        if !self.instance.processing {
            return Err("Traitement CLAP arrêté.".into());
        }
        self.instance.requests.flush.store(false, Ordering::Release);
        self.queue(events, frames as u32);
        let (input_events, sink) = self.event_lists();
        if self.instance.instrument && self.instance.inputs != 0 {
            left.fill(0.0);
            right.fill(0.0);
        }
        let [l, r] = &mut self.output;
        l[..frames].fill(0.0);
        r[..frames].fill(0.0);
        let mut src = [left.as_mut_ptr(), right.as_mut_ptr()];
        let mut dst = [l.as_mut_ptr(), r.as_mut_ptr()];
        let input = Buffer::stereo(&mut src);
        let mut output = Buffer::stereo(&mut dst);
        let block = Process {
            steady_time: self.clock,
            frames: frames as u32,
            transport: null(),
            inputs: if self.instance.inputs == 0 {
                null()
            } else {
                &input
            },
            outputs: &mut output,
            input_count: self.instance.inputs,
            output_count: 1,
            in_events: &input_events,
            out_events: &sink,
        };
        let status = unsafe { (*plugin).process.unwrap()(plugin, &block) };
        self.clock = self.clock.saturating_add(frames as i64);
        if !(1..=4).contains(&status) {
            return Err("Le module CLAP a refusé le bloc audio.".into());
        }
        if !l[..frames]
            .iter()
            .chain(&r[..frames])
            .all(|x| x.is_finite())
        {
            return Err("Sortie CLAP non finie.".into());
        }
        left.copy_from_slice(&l[..frames]);
        right.copy_from_slice(&r[..frames]);
        Ok(())
    }
}

unsafe fn find_plugin(
    factory: &Factory,
    rate: u32,
    max: u32,
    want_instrument: bool,
) -> Result<(Instance, String), String> {
    let count = factory.count.ok_or("Fabrique CLAP incomplète.")?(factory);
    let descriptor = factory.descriptor.ok_or("Descripteurs CLAP absents.")?;
    let mut error = String::from(if want_instrument {
        "Aucun instrument CLAP stéréo compatible."
    } else {
        "Aucun effet audio CLAP stéréo compatible."
    });
    // Prefer declared roles. Older untagged modules require port inspection.
    for tagged in [true, false] {
        for index in 0..count.min(4096) {
            let Some(d) = descriptor(factory, index).as_ref() else {
                continue;
            };
            if d.version[0] == 0
                || d.id.is_null()
                || d.name.is_null()
                || CStr::from_ptr(d.id).is_empty()
            {
                continue;
            }
            let mut effect = false;
            let mut instrument = false;
            let mut notes_only = false;
            if !d.features.is_null() {
                for j in 0..128 {
                    let tag = *d.features.add(j);
                    if tag.is_null() {
                        break;
                    }
                    let feature = CStr::from_ptr(tag);
                    effect |= feature == c"audio-effect";
                    instrument |= feature == c"instrument";
                    notes_only |= feature == c"note-effect";
                }
            }
            let matches = if want_instrument { instrument } else { effect };
            if matches != tagged || (!matches && (instrument || effect || notes_only)) {
                continue;
            }
            let name = CStr::from_ptr(d.name).to_string_lossy();
            if name.trim().is_empty() {
                continue;
            }
            let instance = Instance::create(factory, d.id, want_instrument).and_then(|mut i| {
                i.start(rate, max)?;
                Ok(i)
            });
            match instance {
                Ok(i) => return Ok((i, name.into_owned())),
                Err(reason) => error = reason,
            }
        }
    }
    Err(error)
}

pub fn load(
    lib: &Library,
    rate: u32,
    max_frames: usize,
    instrument: bool,
) -> Result<Box<dyn Effect>, String> {
    if rate == 0 || !(1..=i32::MAX as usize).contains(&max_frames) {
        return Err("Configuration audio CLAP invalide.".into());
    }
    let path = CString::new(lib.path().to_str().ok_or("Chemin CLAP non UTF-8.")?)
        .map_err(|_| "Chemin CLAP invalide.")?;
    // Entry is an exported object, not an exported function. All other pointers
    // are owned by the DSO; the session guard covers every failure after init.
    unsafe {
        let entry = lib
            .symbol(b"clap_entry\0")?
            .cast::<Entry>()
            .as_ref()
            .ok_or("Entrée CLAP absente.")?;
        if entry.version[0] == 0 {
            return Err("Version CLAP incompatible.".into());
        }
        let deinit = entry
            .deinit
            .ok_or("Fermeture de bibliothèque CLAP absente.")?;
        if !entry.init.ok_or("Entrée CLAP incomplète.")?(path.as_ptr()) {
            return Err("Initialisation de bibliothèque CLAP refusée.".into());
        }
        let session = Session(deinit);
        let get_factory = entry.get_factory.ok_or("Entrée CLAP incomplète.")?;
        let factory = get_factory(c"clap.plugin-factory".as_ptr())
            .cast::<Factory>()
            .as_ref()
            .ok_or("Fabrique de plugins CLAP absente.")?;
        let (instance, name) = find_plugin(factory, rate, max_frames as u32, instrument)?;
        Ok(Box::new(Stereo {
            instance,
            _session: session,
            name,
            rate,
            clock: 0,
            output: [vec![0.0; max_frames], vec![0.0; max_frames]],
            packets: Vec::with_capacity(512),
        }))
    }
}
