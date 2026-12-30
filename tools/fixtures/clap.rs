//! Standalone CLAP fixture. Build as a cdylib; needs only std.
//! A stereo effect (default gain 0.5) and a polyphonic test oscillator.
//! The gain buttons exercise clap.gui, parameter flush and output events.

use std::ffi::{c_char, c_void, CStr};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type Text = *const c_char;
type Handle = *const Plugin;
const VERSION: [u32; 3] = [1, 2, 11];
const ID: &CStr = c"local.fluent.fixture.half";
const SYNTH_ID: &CStr = c"local.fluent.fixture.synth";
const GAIN: u32 = 7;

#[repr(C)]
pub struct Entry {
    version: [u32; 3],
    init: extern "C" fn(Text) -> bool,
    deinit: extern "C" fn(),
    factory: unsafe extern "C" fn(Text) -> *const c_void,
}

#[repr(C)]
struct Factory {
    count: extern "C" fn(*const Factory) -> u32,
    descriptor: extern "C" fn(*const Factory, u32) -> *const Descriptor,
    create: unsafe extern "C" fn(*const Factory, *const Host, Text) -> Handle,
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
    restart: *const c_void,
    process: *const c_void,
    callback: *const c_void,
}

#[repr(C)]
struct HostParams {
    rescan: *const c_void,
    clear: *const c_void,
    request_flush: unsafe extern "C" fn(*const Host),
}

#[repr(C)]
struct Descriptor {
    version: [u32; 3],
    id: Text,
    name: Text,
    vendor: Text,
    url: Text,
    manual: Text,
    support: Text,
    plugin_version: Text,
    description: Text,
    features: *const Text,
}

struct Tags([Text; 3]);
// Immutable pointers only, all backing strings live in this DLL's static data.
unsafe impl Sync for Tags {}
unsafe impl Sync for Descriptor {}
static TAGS: Tags = Tags([c"audio-effect".as_ptr(), c"stereo".as_ptr(), null()]);
static INSTRUMENT: Tags = Tags([c"instrument".as_ptr(), c"stereo".as_ptr(), null()]);
static DESC: Descriptor = Descriptor {
    version: VERSION,
    id: ID.as_ptr(),
    name: c"Fluent Half Gain".as_ptr(),
    vendor: c"Fluent Music".as_ptr(),
    url: null(),
    manual: null(),
    support: null(),
    plugin_version: c"1.0".as_ptr(),
    description: c"Stereo validation fixture".as_ptr(),
    features: TAGS.0.as_ptr(),
};
static SYNTH: Descriptor = Descriptor {
    version: VERSION,
    id: SYNTH_ID.as_ptr(),
    name: c"Fluent Test Synth".as_ptr(),
    vendor: c"Fluent Music".as_ptr(),
    url: null(),
    manual: null(),
    support: null(),
    plugin_version: c"1.0".as_ptr(),
    description: c"Polyphonic calibration oscillator".as_ptr(),
    features: INSTRUMENT.0.as_ptr(),
};

#[repr(C)]
struct Plugin {
    descriptor: *const Descriptor,
    data: *mut State,
    init: unsafe extern "C" fn(Handle) -> bool,
    destroy: unsafe extern "C" fn(Handle),
    activate: unsafe extern "C" fn(Handle, f64, u32, u32) -> bool,
    deactivate: unsafe extern "C" fn(Handle),
    start: unsafe extern "C" fn(Handle) -> bool,
    stop: unsafe extern "C" fn(Handle),
    reset: unsafe extern "C" fn(Handle),
    process: unsafe extern "C" fn(Handle, *const Process) -> i32,
    extension: unsafe extern "C" fn(Handle, Text) -> *const c_void,
    callback: extern "C" fn(Handle),
}

#[derive(Clone, Copy, Default)]
struct Voice {
    phase: f64,
    delta: f64,
    level: f64,
}

struct State {
    initialized: bool,
    processing: bool,
    min: u32,
    max: u32,
    synth: bool,
    voices: [Voice; 128],
    controls: Box<Controls>,
    editor: bool,
    window: *mut c_void,
}

struct Controls {
    host: *const Host,
    gain: AtomicU64,
    edited: AtomicBool,
}

impl Controls {
    fn value(&self) -> f64 {
        f64::from_bits(self.gain.load(Ordering::Acquire))
    }

    fn set(&self, x: f64) {
        if x.is_finite() {
            self.gain
                .store(x.clamp(0.0, 1.0).to_bits(), Ordering::Release);
        }
    }

    unsafe fn emit(&self, list: *const OutputEvents) {
        if !self.edited.swap(false, Ordering::AcqRel) {
            return;
        }
        let value = Value {
            header: Header {
                size: std::mem::size_of::<Value>() as u32,
                time: 0,
                space: 0,
                kind: 5,
                flags: 1,
            },
            id: GAIN,
            cookie: null_mut(),
            note_id: -1,
            port: -1,
            channel: -1,
            key: -1,
            value: self.value(),
        };
        if !((*list).push)(list, &value.header) {
            self.edited.store(true, Ordering::Release);
        }
    }
}

#[repr(C)]
struct AudioPorts {
    count: unsafe extern "C" fn(Handle, bool) -> u32,
    get: unsafe extern "C" fn(Handle, u32, bool, *mut Port) -> bool,
}

#[repr(C)]
struct NotePorts {
    count: extern "C" fn(Handle, bool) -> u32,
    get: unsafe extern "C" fn(Handle, u32, bool, *mut NotePort) -> bool,
}

#[repr(C)]
struct NotePort {
    id: u32,
    supported: u32,
    preferred: u32,
    name: [u8; 256],
}

#[repr(C)]
struct Params {
    count: extern "C" fn(Handle) -> u32,
    info: unsafe extern "C" fn(Handle, u32, *mut ParamInfo) -> bool,
    get: unsafe extern "C" fn(Handle, u32, *mut f64) -> bool,
    text: unsafe extern "C" fn(Handle, u32, f64, *mut c_char, u32) -> bool,
    parse: unsafe extern "C" fn(Handle, u32, Text, *mut f64) -> bool,
    flush: unsafe extern "C" fn(Handle, *const InputEvents, *const OutputEvents),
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
struct Header {
    size: u32,
    time: u32,
    space: u16,
    kind: u16,
    flags: u32,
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
struct InputEvents {
    data: *mut c_void,
    count: unsafe extern "C" fn(*const Self) -> u32,
    get: unsafe extern "C" fn(*const Self, u32) -> *const Header,
}

#[repr(C)]
struct OutputEvents {
    data: *mut c_void,
    push: unsafe extern "C" fn(*const Self, *const Header) -> bool,
}

#[repr(C)]
struct Port {
    id: u32,
    name: [u8; 256],
    flags: u32,
    channels: u32,
    kind: Text,
    pair: u32,
}

#[repr(C)]
struct Buffer {
    data: *mut *mut f32,
    data64: *mut *mut f64,
    channels: u32,
    latency: u32,
    constant: u64,
}

#[repr(C)]
struct Process {
    time: i64,
    frames: u32,
    transport: *const c_void,
    input: *const Buffer,
    output: *mut Buffer,
    inputs: u32,
    outputs: u32,
    in_events: *const InputEvents,
    out_events: *const OutputEvents,
}

extern "C" fn open(path: Text) -> bool {
    !path.is_null()
}
extern "C" fn close() {}
unsafe extern "C" fn factory(id: Text) -> *const c_void {
    if !id.is_null() && CStr::from_ptr(id) == c"clap.plugin-factory" {
        std::ptr::from_ref(&FACTORY).cast()
    } else {
        null()
    }
}
extern "C" fn count(_: *const Factory) -> u32 {
    2
}
extern "C" fn descriptor(_: *const Factory, index: u32) -> *const Descriptor {
    match index {
        0 => &DESC,
        1 => &SYNTH,
        _ => null(),
    }
}
unsafe extern "C" fn create(_: *const Factory, host: *const Host, id: Text) -> Handle {
    if host.is_null() || id.is_null() {
        return null();
    }
    let synth = CStr::from_ptr(id) == SYNTH_ID;
    if !synth && CStr::from_ptr(id) != ID {
        return null();
    }
    Box::into_raw(Box::new(Plugin {
        descriptor: if synth { &SYNTH } else { &DESC },
        data: Box::into_raw(Box::new(State {
            initialized: false,
            processing: false,
            min: 0,
            max: 0,
            synth,
            voices: [Voice::default(); 128],
            editor: false,
            window: null_mut(),
            controls: Box::new(Controls {
                host,
                gain: AtomicU64::new(0.5f64.to_bits()),
                edited: AtomicBool::new(false),
            }),
        })),
        init,
        destroy,
        activate,
        deactivate,
        start,
        stop,
        reset,
        process,
        extension,
        callback: noop,
    }))
}
unsafe extern "C" fn init(p: Handle) -> bool {
    let s = &mut *(*p).data;
    !std::mem::replace(&mut s.initialized, true)
}
unsafe extern "C" fn destroy(p: Handle) {
    gui_destroy(p);
    let plugin = Box::from_raw(p.cast_mut());
    drop(Box::from_raw(plugin.data));
}
unsafe extern "C" fn activate(p: Handle, rate: f64, min: u32, max: u32) -> bool {
    let s = &mut *(*p).data;
    if !s.initialized || s.max != 0 || !rate.is_finite() || rate <= 0.0 || min == 0 || max < min {
        return false;
    }
    s.min = min;
    s.max = max;
    for (key, v) in s.voices.iter_mut().enumerate() {
        v.level = 0.0;
        v.delta = 440.0 * 2f64.powf((key as f64 - 69.) / 12.) / rate;
    }
    true
}
unsafe extern "C" fn deactivate(p: Handle) {
    let s = &mut *(*p).data;
    s.max = 0;
    s.processing = false;
}
unsafe extern "C" fn start(p: Handle) -> bool {
    let s = &mut *(*p).data;
    s.max > 0 && !std::mem::replace(&mut s.processing, true)
}
unsafe extern "C" fn stop(p: Handle) {
    (*(*p).data).processing = false;
}
extern "C" fn noop(_: Handle) {}
unsafe extern "C" fn reset(p: Handle) {
    for v in &mut (*(*p).data).voices {
        v.level = 0.0;
    }
}
unsafe extern "C" fn port_count(p: Handle, input: bool) -> u32 {
    u32::from(!input || !(*(*p).data).synth)
}
unsafe extern "C" fn port(p: Handle, index: u32, input: bool, out: *mut Port) -> bool {
    if index >= port_count(p, input) || out.is_null() {
        return false;
    }
    let mut name = [0; 256];
    name[..3].copy_from_slice(if input { b"In\0" } else { b"Out" });
    out.write(Port {
        id: 0,
        name,
        flags: 1,
        channels: 2,
        kind: c"stereo".as_ptr(),
        pair: u32::MAX,
    });
    true
}
extern "C" fn notes_count(_: Handle, input: bool) -> u32 {
    u32::from(input)
}
unsafe extern "C" fn notes_get(_: Handle, i: u32, input: bool, out: *mut NotePort) -> bool {
    if i != 0 || !input || out.is_null() {
        return false;
    }
    let mut name = [0; 256];
    name[..5].copy_from_slice(b"Notes");
    out.write(NotePort {
        id: 0,
        supported: 3,
        preferred: if cfg!(fixture_midi) { 2 } else { 1 },
        name,
    });
    true
}

extern "C" fn param_count(_: Handle) -> u32 {
    1
}
unsafe extern "C" fn param_info(_: Handle, i: u32, info: *mut ParamInfo) -> bool {
    if i != 0 || info.is_null() {
        return false;
    }
    let mut name = [0; 256];
    name[..4].copy_from_slice(b"Gain");
    info.write(ParamInfo {
        id: GAIN,
        flags: 32,
        cookie: null_mut(),
        name,
        module: [0; 1024],
        min: 0.0,
        max: 1.0,
        default: 0.5,
    });
    true
}
unsafe extern "C" fn param_get(p: Handle, id: u32, out: *mut f64) -> bool {
    if id != GAIN || out.is_null() {
        return false;
    }
    out.write((*(*p).data).controls.value());
    true
}
unsafe extern "C" fn param_text(_: Handle, id: u32, x: f64, out: *mut c_char, len: u32) -> bool {
    if id != GAIN || out.is_null() || !x.is_finite() {
        return false;
    }
    let text = format!("{:.1}%\0", 100.0 * x);
    if text.len() > len as usize {
        return false;
    }
    std::ptr::copy_nonoverlapping(text.as_ptr(), out.cast(), text.len());
    true
}
unsafe extern "C" fn param_parse(_: Handle, id: u32, text: Text, out: *mut f64) -> bool {
    if id != GAIN || text.is_null() || out.is_null() {
        return false;
    }
    let text = CStr::from_ptr(text).to_string_lossy();
    let Ok(value) = text.trim().trim_end_matches('%').trim().parse::<f64>() else {
        return false;
    };
    if !(0.0..=100.0).contains(&value) {
        return false;
    }
    out.write(value / 100.0);
    true
}
unsafe extern "C" fn flush(p: Handle, input: *const InputEvents, output: *const OutputEvents) {
    let s = &mut *(*p).data;
    s.controls.emit(output);
    for i in 0..((*input).count)(input) {
        let event = ((*input).get)(input, i);
        if !event.is_null() && (*event).kind == 5 {
            s.apply(event);
        }
    }
}

static PARAMS: Params = Params {
    count: param_count,
    info: param_info,
    get: param_get,
    text: param_text,
    parse: param_parse,
    flush,
};
static NOTES: NotePorts = NotePorts {
    count: notes_count,
    get: notes_get,
};

unsafe extern "C" fn extension(p: Handle, id: Text) -> *const c_void {
    if id.is_null() {
        return null();
    }
    match CStr::from_ptr(id).to_bytes() {
        b"clap.audio-ports" => std::ptr::from_ref(&PORTS).cast(),
        b"clap.note-ports" if (*(*p).data).synth => std::ptr::from_ref(&NOTES).cast(),
        b"clap.params" => std::ptr::from_ref(&PARAMS).cast(),
        b"clap.gui" => std::ptr::from_ref(&GUI).cast(),
        _ => null(),
    }
}

impl State {
    fn note(&mut self, key: i16, level: f64) {
        if key == -1 && level == 0.0 {
            for v in &mut self.voices {
                v.level = 0.0;
            }
        } else if let Some(v) = self.voices.get_mut(key as usize) {
            v.phase = 0.0;
            v.level = level.clamp(0.0, 1.0);
        }
    }

    unsafe fn apply(&mut self, event: *const Header) {
        let h = &*event;
        if h.space != 0 {
            return;
        }
        match h.kind {
            0..=2 if self.synth && h.size as usize >= std::mem::size_of::<Note>() => {
                let n = &*event.cast::<Note>();
                self.note(n.key, if h.kind == 0 { n.velocity } else { 0.0 });
            }
            5 if h.size as usize >= std::mem::size_of::<Value>() => {
                let p = &*event.cast::<Value>();
                if p.id == GAIN {
                    self.controls.set(p.value);
                }
            }
            10 if self.synth && h.size as usize >= std::mem::size_of::<Midi>() => {
                let [status, key, v] = (*event.cast::<Midi>()).bytes;
                match status & 0xf0 {
                    0x90 => self.note(key as i16, f64::from(v) / 127.0),
                    0x80 => self.note(key as i16, 0.0),
                    0xb0 if matches!(key, 120 | 123) => self.note(-1, 0.0),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn oscillator(&mut self) -> f32 {
        let mut sum = 0.0;
        for v in &mut self.voices {
            if v.level == 0.0 {
                continue;
            }
            sum += v.level * (v.phase * std::f64::consts::TAU).cos();
            v.phase = (v.phase + v.delta).fract();
        }
        (sum * 0.2).clamp(-1.0, 1.0) as f32
    }
}

unsafe extern "C" fn process(p: Handle, data: *const Process) -> i32 {
    let s = &mut *(*p).data;
    let Some(block) = data.as_ref() else {
        return 0;
    };
    if !s.processing
        || !(s.min..=s.max).contains(&block.frames)
        || block.inputs != u32::from(!s.synth)
        || block.outputs != 1
        || block.in_events.is_null()
        || block.out_events.is_null()
    {
        return 0;
    }
    let Some(dst) = block.output.as_mut() else {
        return 0;
    };
    if dst.channels != 2 || dst.data.is_null() || !dst.data64.is_null() {
        return 0;
    }
    let output = [*dst.data, *dst.data.add(1)];
    if output.iter().any(|ch| ch.is_null()) {
        return 0;
    }
    let mut input = [null_mut(); 2];
    if !s.synth {
        let Some(src) = block.input.as_ref() else {
            return 0;
        };
        if src.channels != 2 || src.data.is_null() || !src.data64.is_null() {
            return 0;
        }
        for ch in 0..2 {
            input[ch] = *src.data.add(ch);
            if input[ch].is_null() || input[ch] == output[ch] {
                return 0;
            }
        }
    }
    dst.constant = 0;
    let list = &*block.in_events;
    let count = (list.count)(list);
    let mut index = 0;
    let mut cursor = 0;
    s.controls.emit(block.out_events);
    // Render up to, but not including, each event's sample position.
    while cursor < block.frames {
        let next = if index < count {
            (list.get)(list, index)
        } else {
            null()
        };
        let end = if next.is_null() {
            block.frames
        } else {
            (*next).time
        };
        if end < cursor || end > block.frames {
            return 0;
        }
        let gain = s.controls.value() as f32;
        for i in cursor as usize..end as usize {
            let tone = if s.synth { s.oscillator() } else { 0.0 };
            for ch in 0..2 {
                let x = if s.synth { tone } else { *input[ch].add(i) };
                *output[ch].add(i) = x * gain;
            }
        }
        if !next.is_null() {
            s.apply(next);
            index += 1;
        }
        cursor = end;
    }
    1
}

// Fixed-size child view. The window belongs to the bridge UI thread, not
// the audio callback. Button notifications use a private child as the parent.
type Hwnd = *mut c_void;
type Subclass = unsafe extern "system" fn(Hwnd, u32, usize, isize, usize, usize) -> isize;
#[link(name = "user32")]
extern "system" {
    fn CreateWindowExA(
        ex: u32,
        class: Text,
        text: Text,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Hwnd,
        menu: usize,
        instance: Hwnd,
        param: *mut c_void,
    ) -> Hwnd;
    fn ShowWindow(window: Hwnd, command: i32) -> i32;
    fn DestroyWindow(window: Hwnd) -> i32;
}
#[link(name = "comctl32")]
extern "system" {
    fn SetWindowSubclass(window: Hwnd, proc: Subclass, id: usize, data: usize) -> i32;
    fn RemoveWindowSubclass(window: Hwnd, proc: Subclass, id: usize) -> i32;
    fn DefSubclassProc(window: Hwnd, msg: u32, wp: usize, lp: isize) -> isize;
}

#[repr(C)]
struct Window {
    api: Text,
    hwnd: Hwnd,
}

#[repr(C)]
struct Gui {
    supported: unsafe extern "C" fn(Handle, Text, bool) -> bool,
    preferred: unsafe extern "C" fn(Handle, *mut Text, *mut bool) -> bool,
    create: unsafe extern "C" fn(Handle, Text, bool) -> bool,
    destroy: unsafe extern "C" fn(Handle),
    scale: extern "C" fn(Handle, f64) -> bool,
    size: unsafe extern "C" fn(Handle, *mut u32, *mut u32) -> bool,
    can_resize: extern "C" fn(Handle) -> bool,
    hints: extern "C" fn(Handle, *mut c_void) -> bool,
    adjust_size: extern "C" fn(Handle, *mut u32, *mut u32) -> bool,
    set_size: extern "C" fn(Handle, u32, u32) -> bool,
    set_parent: unsafe extern "C" fn(Handle, *const Window) -> bool,
    transient: extern "C" fn(Handle, *const Window) -> bool,
    title: extern "C" fn(Handle, Text),
    show: unsafe extern "C" fn(Handle) -> bool,
    hide: unsafe extern "C" fn(Handle) -> bool,
}

const WIDTH: i32 = 360;
const HEIGHT: i32 = 90;
const WS_CHILD: u32 = 0x40000000;
const WS_VISIBLE: u32 = 0x10000000;
const FIRST_BUTTON: usize = 100;

unsafe extern "system" fn on_message(
    window: Hwnd,
    msg: u32,
    wp: usize,
    lp: isize,
    id: usize,
    data: usize,
) -> isize {
    if msg == 0x111 && (FIRST_BUTTON..FIRST_BUTTON + 5).contains(&wp) {
        // WM_COMMAND, BN_CLICKED
        let c = &*(data as *const Controls);
        c.set((wp - FIRST_BUTTON) as f64 / 4.0);
        c.edited.store(true, Ordering::Release);
        let api = ((*c.host).extension)(c.host, c"clap.params".as_ptr());
        if let Some(params) = api.cast::<HostParams>().as_ref() {
            (params.request_flush)(c.host);
        }
        return 0;
    }
    if msg == 0x82 {
        RemoveWindowSubclass(window, on_message, id);
    } // WM_NCDESTROY
    DefSubclassProc(window, msg, wp, lp)
}

unsafe extern "C" fn supported(_: Handle, api: Text, floating: bool) -> bool {
    !floating && !api.is_null() && CStr::from_ptr(api) == c"win32"
}
unsafe extern "C" fn preferred(_: Handle, api: *mut Text, floating: *mut bool) -> bool {
    if api.is_null() || floating.is_null() {
        return false;
    }
    api.write(c"win32".as_ptr());
    floating.write(false);
    true
}
unsafe extern "C" fn gui_create(p: Handle, api: Text, floating: bool) -> bool {
    supported(p, api, floating) && !std::mem::replace(&mut (*(*p).data).editor, true)
}
unsafe extern "C" fn gui_destroy(p: Handle) {
    let s = &mut *(*p).data;
    s.editor = false;
    let window = std::mem::replace(&mut s.window, null_mut());
    if !window.is_null() {
        DestroyWindow(window);
    }
}
unsafe extern "C" fn gui_size(p: Handle, w: *mut u32, h: *mut u32) -> bool {
    if !(*(*p).data).editor || w.is_null() || h.is_null() {
        return false;
    }
    w.write(WIDTH as u32);
    h.write(HEIGHT as u32);
    true
}
unsafe extern "C" fn set_parent(p: Handle, window: *const Window) -> bool {
    let s = &mut *(*p).data;
    let Some(parent) = window.as_ref() else {
        return false;
    };
    if !s.editor || !s.window.is_null() || parent.hwnd.is_null() || !supported(p, parent.api, false)
    {
        return false;
    }
    let view = CreateWindowExA(
        0,
        c"STATIC".as_ptr(),
        c"".as_ptr(),
        WS_CHILD,
        0,
        0,
        WIDTH,
        HEIGHT,
        parent.hwnd,
        0,
        null_mut(),
        null_mut(),
    );
    if view.is_null() {
        return false;
    }
    s.window = view;
    let controls = std::ptr::from_ref(&*s.controls) as usize;
    if SetWindowSubclass(view, on_message, 1, controls) == 0 {
        return false;
    }
    let caption = CreateWindowExA(
        0,
        c"STATIC".as_ptr(),
        c"Fluent Music  /  Gain".as_ptr(),
        WS_CHILD | WS_VISIBLE,
        12,
        10,
        330,
        20,
        view,
        0,
        null_mut(),
        null_mut(),
    );
    if caption.is_null() {
        return false;
    }
    for (i, label) in [c"0 %", c"25 %", c"50 %", c"75 %", c"100 %"]
        .iter()
        .enumerate()
    {
        let button = CreateWindowExA(
            0,
            c"BUTTON".as_ptr(),
            label.as_ptr(),
            WS_CHILD | WS_VISIBLE | 0x10000,
            12 + i as i32 * 68,
            36,
            64,
            40,
            view,
            FIRST_BUTTON + i,
            null_mut(),
            null_mut(),
        );
        if button.is_null() {
            return false;
        }
    }
    true
}
unsafe extern "C" fn gui_show(p: Handle) -> bool {
    let w = (*(*p).data).window;
    if w.is_null() {
        return false;
    }
    ShowWindow(w, 5);
    true
}
unsafe extern "C" fn gui_hide(p: Handle) -> bool {
    let w = (*(*p).data).window;
    if w.is_null() {
        return false;
    }
    ShowWindow(w, 0);
    true
}
extern "C" fn scale(_: Handle, _: f64) -> bool {
    false
}
extern "C" fn can_resize(_: Handle) -> bool {
    false
}
extern "C" fn hints(_: Handle, _: *mut c_void) -> bool {
    false
}
extern "C" fn adjust_size(_: Handle, _: *mut u32, _: *mut u32) -> bool {
    false
}
extern "C" fn set_size(_: Handle, w: u32, h: u32) -> bool {
    w == WIDTH as u32 && h == HEIGHT as u32
}
extern "C" fn transient(_: Handle, _: *const Window) -> bool {
    false
}
extern "C" fn title(_: Handle, _: Text) {}
static GUI: Gui = Gui {
    supported,
    preferred,
    create: gui_create,
    destroy: gui_destroy,
    scale,
    size: gui_size,
    can_resize,
    hints,
    adjust_size,
    set_size,
    set_parent,
    transient,
    title,
    show: gui_show,
    hide: gui_hide,
};

static PORTS: AudioPorts = AudioPorts {
    count: port_count,
    get: port,
};
static FACTORY: Factory = Factory {
    count,
    descriptor,
    create,
};
#[no_mangle]
pub static clap_entry: Entry = Entry {
    version: VERSION,
    init: open,
    deinit: close,
    factory,
};
