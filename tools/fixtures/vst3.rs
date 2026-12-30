//! Standalone Windows x64 test DLL. One instance, two classes, a shared gain control.
//! Build with rustc --edition 2021 --crate-type cdylib vst3.rs -o gain.vst3.
//! Independent, deliberately strict probe for the bridge's VST 3 interface.

use std::ffi::{c_void, CStr};
use std::ptr::{addr_of, null_mut};
use std::sync::atomic::AtomicPtr;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::SeqCst};

type Ptr = *mut c_void;
type Id = [u8; 16];
const CLASS: Id = *b"FluentGainProbe1";
const SYNTH_CLASS: Id = *b"FluentSynthTest1";
const EDIT_ID: Id = [
    0xe3, 0xbb, 0xd7, 0xdc, 0x42, 0x77, 0x8d, 0x44, 0xa8, 0x74, 0xaa, 0xcc, 0x97, 0x9c, 0x75, 0x9e,
];
const VIEW_ID: Id = [
    0x07, 0x25, 0xc3, 0x5b, 0x60, 0xd0, 0xea, 0x49, 0xa6, 0x15, 0x1b, 0x52, 0x2b, 0x75, 0x5b, 0x29,
];
const UNKNOWN: Id = [0, 0, 0, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46];
const FACTORY_ID: Id = [
    0x1c, 0x81, 0x4d, 0x7a, 0x11, 0x52, 0x1f, 0x4a, 0xae, 0xd9, 0xd2, 0xee, 0x0b, 0x43, 0xbf, 0x9f,
];
const BASE: Id = [
    0xdb, 0x8d, 0x88, 0x22, 0x6e, 0x15, 0xae, 0x45, 0x83, 0x58, 0xb3, 0x48, 0x08, 0x19, 0x06, 0x25,
];
const COMPONENT_ID: Id = [
    0x31, 0xff, 0x31, 0xe8, 0xd5, 0xf2, 0x01, 0x43, 0x92, 0x8e, 0xbb, 0xee, 0x25, 0x69, 0x78, 0x02,
];
const PROCESSOR_ID: Id = [
    0x99, 0x3f, 0x04, 0x42, 0xda, 0xb7, 0x3c, 0x45, 0xa5, 0x69, 0xe7, 0x9d, 0x9a, 0xae, 0xc3, 0x3d,
];
const HOST_ID: Id = [
    0xcc, 0x95, 0xe5, 0x58, 0x2d, 0xdb, 0x69, 0x49, 0x8b, 0x6a, 0xaf, 0x8c, 0x36, 0xa6, 0x64, 0xe5,
];
const NO_INTERFACE: i32 = 0x80004002u32 as i32;

#[repr(transparent)]
struct Methods<const N: usize>([*const (); N]);
// Immutable addresses of functions with static lifetime.
unsafe impl<const N: usize> Sync for Methods<N> {}
macro_rules! table {
    ($name:ident, $n:literal, $($method:ident),+ $(,)?) => {
        static $name: &Methods<$n> = &Methods([$($method as *const ()),+]);
    };
}
table!(
    FACTORY,
    7,
    query,
    retain,
    release,
    factory_info,
    count,
    class_info,
    create
);
table!(
    COMPONENT,
    14,
    query,
    retain,
    release,
    initialize,
    terminate,
    controller,
    io_mode,
    bus_count,
    bus_info,
    routing,
    activate_bus,
    set_active,
    stream,
    stream
);
table!(
    PROCESSOR,
    11,
    query,
    retain,
    release,
    arrange,
    arrangement,
    supports,
    zero,
    setup,
    processing,
    process,
    zero
);

table!(
    EDIT,
    18,
    query,
    retain,
    release,
    initialize,
    terminate,
    stream,
    stream,
    stream,
    param_count,
    param_info,
    string_for_value,
    value_for_string,
    convert,
    convert,
    get_normalized,
    set_normalized,
    set_handler,
    create_view
);
table!(
    VIEW,
    15,
    query,
    retain,
    release,
    supports_platform,
    attach,
    remove,
    wheel,
    key,
    key,
    get_size,
    on_size,
    focus,
    set_frame,
    can_resize,
    constrain
);

static INSTRUMENT: AtomicBool = AtomicBool::new(false);
static GAIN: AtomicU64 = AtomicU64::new(0.5f64.to_bits());
static UI_GAIN: AtomicU64 = AtomicU64::new(0.5f64.to_bits());
static HANDLER: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static FRAME: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static BUTTON: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static PITCH: AtomicI32 = AtomicI32::new(-1);
static VELOCITY: AtomicU32 = AtomicU32::new(0);
static PHASE: AtomicU64 = AtomicU64::new(0);

static LOADED: AtomicBool = AtomicBool::new(false);
static FACTORY_REFS: AtomicU32 = AtomicU32::new(0);
static INSTANCE_REFS: AtomicU32 = AtomicU32::new(0);
static INITIALIZED: AtomicBool = AtomicBool::new(false);
static LIMIT: AtomicI32 = AtomicI32::new(0);
static BUSES: AtomicU32 = AtomicU32::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);
static RATE: AtomicU64 = AtomicU64::new(0);
static POSITION: AtomicU64 = AtomicU64::new(0);

#[no_mangle]
pub extern "system" fn InitDll() -> bool {
    !LOADED.swap(true, SeqCst)
}

#[no_mangle]
pub extern "system" fn ExitDll() -> bool {
    // A failed teardown leaves LOADED set, making the next InitDll fail.
    INSTANCE_REFS.load(SeqCst) == 0
        && FACTORY_REFS.load(SeqCst) == 0
        && !INITIALIZED.load(SeqCst)
        && BUTTON.load(SeqCst).is_null()
        && HANDLER.load(SeqCst).is_null()
        && FRAME.load(SeqCst).is_null()
        && LOADED.swap(false, SeqCst)
}

#[no_mangle]
pub extern "system" fn GetPluginFactory() -> Ptr {
    if !LOADED.load(SeqCst) {
        return null_mut();
    }
    let ptr = addr_of!(FACTORY) as Ptr;
    retain(ptr);
    ptr
}

fn refs(this: Ptr) -> &'static AtomicU32 {
    if this == addr_of!(FACTORY) as Ptr {
        &FACTORY_REFS
    } else {
        &INSTANCE_REFS
    }
}
extern "system" fn retain(this: Ptr) -> u32 {
    refs(this).fetch_add(1, SeqCst).wrapping_add(1)
}
extern "system" fn release(this: Ptr) -> u32 {
    refs(this).fetch_sub(1, SeqCst).wrapping_sub(1)
}
unsafe extern "system" fn query(this: Ptr, id: *const Id, out: *mut Ptr) -> i32 {
    if id.is_null() || out.is_null() {
        return NO_INTERFACE;
    }
    *out = null_mut();
    if this == addr_of!(FACTORY) as Ptr {
        if matches!(*id, FACTORY_ID | UNKNOWN) {
            *out = this;
        }
    } else if this == addr_of!(VIEW) as Ptr {
        if matches!(*id, VIEW_ID | UNKNOWN) {
            *out = this;
        }
    } else {
        *out = match *id {
            EDIT_ID => addr_of!(EDIT) as Ptr,
            COMPONENT_ID | BASE | UNKNOWN => addr_of!(COMPONENT) as Ptr,
            PROCESSOR_ID => addr_of!(PROCESSOR) as Ptr,
            _ => null_mut(),
        };
    }
    if (*out).is_null() {
        return NO_INTERFACE;
    }
    retain(*out);
    0
}

#[repr(C)]
struct FactoryInfo {
    vendor: [u8; 64],
    url: [u8; 256],
    email: [u8; 128],
    flags: i32,
}
unsafe extern "system" fn factory_info(_: Ptr, out: *mut FactoryInfo) -> i32 {
    if out.is_null() {
        return 1;
    }
    let mut info: FactoryInfo = std::mem::zeroed();
    info.vendor[..12].copy_from_slice(b"Fluent Music");
    out.write(info);
    0
}
extern "system" fn count(_: Ptr) -> i32 {
    2
}
#[repr(C)]
struct ClassInfo {
    id: Id,
    instances: i32,
    category: [u8; 32],
    name: [u8; 64],
}
unsafe extern "system" fn class_info(_: Ptr, index: i32, out: *mut ClassInfo) -> i32 {
    if !(0..2).contains(&index) || out.is_null() {
        return 1;
    }
    let mut info = ClassInfo {
        id: if index == 0 { CLASS } else { SYNTH_CLASS },
        instances: 1,
        category: [0; 32],
        name: [0; 64],
    };
    info.category[..18].copy_from_slice(b"Audio Module Class");
    let name: &[u8] = if index == 0 {
        b"Fluent Test Gain 0.5"
    } else {
        b"Fluent Test Synth"
    };
    info.name[..name.len()].copy_from_slice(name);
    out.write(info);
    0
}
unsafe extern "system" fn create(_: Ptr, class: *const Id, id: *const Id, out: *mut Ptr) -> i32 {
    if out.is_null() {
        return 1;
    }
    *out = null_mut();
    if class.is_null() || !matches!(*class, CLASS | SYNTH_CLASS) || INSTANCE_REFS.load(SeqCst) != 0
    {
        return 1;
    }
    INSTRUMENT.store(*class == SYNTH_CLASS, SeqCst);
    UI_GAIN.store(0.5f64.to_bits(), SeqCst);
    GAIN.store(0.5f64.to_bits(), SeqCst);
    PITCH.store(-1, SeqCst);
    query(addr_of!(COMPONENT) as Ptr, id, out)
}

#[repr(C)]
struct Host {
    query: unsafe extern "system" fn(Ptr, *const Id, *mut Ptr) -> i32,
    retain: usize,
    release: unsafe extern "system" fn(Ptr) -> u32,
    name: unsafe extern "system" fn(Ptr, *mut u16) -> i32,
}
unsafe extern "system" fn initialize(_: Ptr, host: Ptr) -> i32 {
    if host.is_null() || INITIALIZED.load(SeqCst) {
        return 1;
    }
    let mut application = null_mut();
    let base = *host.cast::<*const Host>();
    if ((*base).query)(host, &HOST_ID, &mut application) != 0 || application.is_null() {
        return 1;
    }
    let methods = *application.cast::<*const Host>();
    let mut name = [0u16; 128];
    let ok = ((*methods).name)(application, name.as_mut_ptr()) == 0 && name[0] != 0;
    ((*methods).release)(application);
    if !ok {
        return 1;
    }
    INITIALIZED.store(true, SeqCst);
    0
}
extern "system" fn terminate(_: Ptr) -> i32 {
    if ACTIVE.load(SeqCst) || BUSES.load(SeqCst) != 0 || RUNNING.load(SeqCst) {
        return 1;
    }
    INITIALIZED.store(false, SeqCst);
    LIMIT.store(0, SeqCst);
    0
}
extern "system" fn controller(_: Ptr, _: *mut Id) -> i32 {
    1
}
extern "system" fn io_mode(_: Ptr, _: i32) -> i32 {
    0
}
extern "system" fn routing(_: Ptr, _: Ptr, _: Ptr) -> i32 {
    1
}
extern "system" fn stream(_: Ptr, _: Ptr) -> i32 {
    1
}
extern "system" fn bus_count(_: Ptr, media: i32, dir: i32) -> i32 {
    let main = dir == 1 && media == 0;
    let input = dir == 0 && media == i32::from(INSTRUMENT.load(SeqCst));
    i32::from((main || input) && INITIALIZED.load(SeqCst))
}
#[repr(C)]
struct BusInfo {
    media: i32,
    dir: i32,
    channels: i32,
    name: [u16; 128],
    kind: i32,
    flags: u32,
}
unsafe extern "system" fn bus_info(
    this: Ptr,
    media: i32,
    dir: i32,
    index: i32,
    out: *mut BusInfo,
) -> i32 {
    if bus_count(this, media, dir) != 1 || index != 0 || out.is_null() {
        return 1;
    }
    let mut info = BusInfo {
        media,
        dir,
        channels: if media == 1 { 16 } else { 2 },
        name: [0; 128],
        kind: 0,
        flags: 1,
    };
    info.name[0] = if dir == 0 { b'I' } else { b'O' } as u16;
    out.write(info);
    0
}
extern "system" fn activate_bus(this: Ptr, media: i32, dir: i32, index: i32, enable: u8) -> i32 {
    if bus_count(this, media, dir) != 1 || index != 0 || ACTIVE.load(SeqCst) {
        return 1;
    }
    if enable == 1 {
        BUSES.fetch_or(1 << dir, SeqCst);
    } else {
        BUSES.fetch_and(!(1 << dir), SeqCst);
    }
    0
}
extern "system" fn set_active(_: Ptr, enable: u8) -> i32 {
    if RUNNING.load(SeqCst) || LIMIT.load(SeqCst) <= 0 || BUSES.load(SeqCst) != 3 {
        return 1;
    }
    ACTIVE.store(enable == 1, SeqCst);
    0
}
unsafe extern "system" fn arrange(
    _: Ptr,
    input: *mut u64,
    ins: i32,
    output: *mut u64,
    outs: i32,
) -> i32 {
    i32::from(
        outs != 1
            || output.is_null()
            || *output != 3
            || if INSTRUMENT.load(SeqCst) {
                ins != 0
            } else {
                ins != 1 || input.is_null() || *input != 3
            },
    )
}
unsafe extern "system" fn arrangement(_: Ptr, dir: i32, index: i32, out: *mut u64) -> i32 {
    if out.is_null() || index != 0 || !matches!(dir, 0 | 1) {
        return 1;
    }
    *out = 3;
    0
}
extern "system" fn supports(_: Ptr, format: i32) -> i32 {
    i32::from(format != 0)
}
extern "system" fn zero(_: Ptr) -> u32 {
    0
}
#[repr(C)]
struct Setup {
    mode: i32,
    format: i32,
    limit: i32,
    rate: f64,
}
unsafe extern "system" fn setup(_: Ptr, args: *const Setup) -> i32 {
    let Some(s) = args.as_ref() else { return 1 };
    if ACTIVE.load(SeqCst) || s.mode != 0 || s.format != 0 || s.limit < 1 || s.rate <= 0.0 {
        return 1;
    }
    LIMIT.store(s.limit, SeqCst);
    RATE.store(s.rate.to_bits(), SeqCst);
    POSITION.store(0, SeqCst);
    0
}
extern "system" fn processing(_: Ptr, enable: u8) -> i32 {
    if !ACTIVE.load(SeqCst) {
        return 1;
    }
    RUNNING.store(enable == 1, SeqCst);
    0
}
#[repr(C)]
struct Bus {
    count: i32,
    silence: u64,
    channels: *mut *mut f32,
}
#[repr(C)]
struct Time {
    flags: u32,
    rate: f64,
    position: i64,
}
#[repr(C)]
struct Data {
    mode: i32,
    format: i32,
    frames: i32,
    ins: i32,
    outs: i32,
    input: *mut Bus,
    output: *mut Bus,
    params_in: Ptr,
    params_out: Ptr,
    events_in: Ptr,
    events_out: Ptr,
    time: *const Time,
}

// Independent reads of the VST 3 parameter and event callback interfaces.
#[repr(C)]
struct Queues {
    base: [usize; 3],
    count: unsafe extern "system" fn(Ptr) -> i32,
    get: unsafe extern "system" fn(Ptr, i32) -> Ptr,
}
#[repr(C)]
struct Points {
    base: [usize; 3],
    id: unsafe extern "system" fn(Ptr) -> u32,
    count: unsafe extern "system" fn(Ptr) -> i32,
    get: unsafe extern "system" fn(Ptr, i32, *mut i32, *mut f64) -> i32,
}
#[repr(C)]
#[derive(Default)]
struct Note {
    bus: i32,
    offset: i32,
    ppq: f64,
    flags: u16,
    kind: u16,
    _alignment: u32,
    channel: i16,
    pitch: i16,
    off_velocity: f32,
    on_velocity: f32,
    length: i32,
    id: i32,
    _tail: u32,
}
#[repr(C)]
struct Notes {
    base: [usize; 3],
    count: unsafe extern "system" fn(Ptr) -> i32,
    get: unsafe extern "system" fn(Ptr, i32, *mut Note) -> i32,
}

unsafe extern "system" fn process(this: Ptr, block: *mut Data) -> i32 {
    let Some(data) = block.as_ref() else { return 1 };
    let synth = INSTRUMENT.load(SeqCst);
    if this != addr_of!(PROCESSOR) as Ptr
        || !RUNNING.load(SeqCst)
        || data.mode != 0
        || data.format != 0
        || data.ins != i32::from(!synth)
        || data.outs != 1
        || data.frames <= 0
        || data.frames > LIMIT.load(SeqCst)
        || data.params_in.is_null()
        || (synth && data.events_in.is_null())
    {
        return 1;
    }
    let Some(time) = data.time.as_ref() else {
        return 1;
    };
    if time.rate.to_bits() != RATE.load(SeqCst) || time.position as u64 != POSITION.load(SeqCst) {
        return 1;
    }
    let Some(output) = data.output.as_ref() else {
        return 1;
    };
    if output.count != 2 || output.channels.is_null() {
        return 1;
    }
    let dst = [*output.channels, *output.channels.add(1)];
    if dst.iter().any(|p| p.is_null()) {
        return 1;
    }
    let mut src: [*mut f32; 2] = [null_mut(); 2];
    if !synth {
        let Some(input) = data.input.as_ref() else {
            return 1;
        };
        if input.count != 2 || input.channels.is_null() {
            return 1;
        }
        src = [*input.channels, *input.channels.add(1)];
        if src.iter().any(|p| p.is_null() || dst.contains(p)) {
            return 1;
        }
    }
    let queues = &**data.params_in.cast::<*const Queues>();
    let mut gain_queue = null_mut();
    let mut points = 0;
    for q in 0..(queues.count)(data.params_in) {
        let ptr = (queues.get)(data.params_in, q);
        if ptr.is_null() {
            return 1;
        }
        let methods = &**ptr.cast::<*const Points>();
        if (methods.id)(ptr) == 7 {
            gain_queue = ptr;
            points = (methods.count)(ptr);
            break;
        }
    }
    let mut events = 0;
    if synth {
        let notes = &**data.events_in.cast::<*const Notes>();
        events = (notes.count)(data.events_in);
    }
    let mut gain = f64::from_bits(GAIN.load(SeqCst));
    let mut pitch = PITCH.load(SeqCst);
    let mut velocity = f32::from_bits(VELOCITY.load(SeqCst));
    let mut phase = f64::from_bits(PHASE.load(SeqCst));
    let phase_step = |pitch: i32| {
        std::f64::consts::TAU * 440.0 * 2.0f64.powf((pitch - 69) as f64 / 12.0) / time.rate
    };
    let mut step = phase_step(pitch);
    let (mut point, mut event) = (0, 0);
    for frame in 0..data.frames {
        while point < points {
            let p = &**gain_queue.cast::<*const Points>();
            let (mut offset, mut value) = (0, 0.0);
            if (p.get)(gain_queue, point, &mut offset, &mut value) != 0 {
                return 1;
            }
            if offset > frame {
                break;
            }
            if offset < frame || !(0.0..=1.0).contains(&value) {
                return 1;
            }
            gain = value;
            point += 1;
        }
        while event < events {
            let notes = &**data.events_in.cast::<*const Notes>();
            let mut note = Note::default();
            if (notes.get)(data.events_in, event, &mut note) != 0 {
                return 1;
            }
            if note.offset > frame {
                break;
            }
            if note.offset < frame || note.bus != 0 || note.channel != 0 {
                return 1;
            }
            match note.kind {
                0 => {
                    pitch = note.pitch.into();
                    step = phase_step(pitch);
                    velocity = note.on_velocity;
                    phase = 0.0;
                }
                1 if pitch == note.pitch as i32 => {
                    pitch = -1;
                    velocity = 0.0;
                }
                _ => {}
            }
            event += 1;
        }
        let i = frame as usize;
        if synth {
            let sample = if pitch < 0 {
                0.0
            } else {
                (phase.cos() * gain) as f32 * velocity
            };
            *dst[0].add(i) = sample;
            *dst[1].add(i) = sample;
            phase = (phase + step) % std::f64::consts::TAU;
        } else {
            for ch in 0..2 {
                *dst[ch].add(i) = *src[ch].add(i) * gain as f32;
            }
        }
    }
    if event != events || point != points {
        return 1;
    }
    GAIN.store(gain.to_bits(), SeqCst);
    PHASE.store(phase.to_bits(), SeqCst);
    PITCH.store(pitch, SeqCst);
    VELOCITY.store(velocity.to_bits(), SeqCst);
    POSITION.fetch_add(data.frames as u64, SeqCst);
    0
}

#[repr(C)]
struct ParamInfo {
    id: u32,
    title: [u16; 128],
    short: [u16; 128],
    units: [u16; 128],
    steps: i32,
    default_value: f64,
    unit: i32,
    flags: i32,
}
extern "system" fn param_count(_: Ptr) -> i32 {
    1
}
unsafe extern "system" fn param_info(_: Ptr, index: i32, out: *mut ParamInfo) -> i32 {
    if index != 0 || out.is_null() {
        return 1;
    }
    let mut info: ParamInfo = std::mem::zeroed();
    info.id = 7;
    for (i, c) in "Gain".encode_utf16().enumerate() {
        info.title[i] = c;
        info.short[i] = c;
    }
    info.default_value = 0.5;
    info.flags = 1;
    out.write(info);
    0
}
unsafe extern "system" fn string_for_value(_: Ptr, id: u32, value: f64, out: *mut u16) -> i32 {
    if id != 7 || out.is_null() {
        return 1;
    }
    for (i, c) in format!("{:.1} %\0", 100.0 * value)
        .encode_utf16()
        .enumerate()
    {
        out.add(i).write(c);
    }
    0
}
extern "system" fn value_for_string(_: Ptr, _: u32, _: *mut u16, _: *mut f64) -> i32 {
    1
}
extern "system" fn convert(_: Ptr, _: u32, value: f64) -> f64 {
    value
}
extern "system" fn get_normalized(_: Ptr, id: u32) -> f64 {
    if id == 7 {
        f64::from_bits(UI_GAIN.load(SeqCst))
    } else {
        0.0
    }
}
extern "system" fn set_normalized(_: Ptr, id: u32, value: f64) -> i32 {
    if id != 7 || !(0.0..=1.0).contains(&value) {
        return 1;
    }
    if UI_GAIN.swap(value.to_bits(), SeqCst) != value.to_bits() {
        unsafe {
            update_label();
        }
    }
    0
}
#[repr(C)]
struct Callback {
    query: usize,
    retain: unsafe extern "system" fn(Ptr) -> u32,
    release: unsafe extern "system" fn(Ptr) -> u32,
}
unsafe fn replace(slot: &AtomicPtr<c_void>, ptr: Ptr) {
    if !ptr.is_null() {
        let table = &**ptr.cast::<*const Callback>();
        (table.retain)(ptr);
    }
    let old = slot.swap(ptr, SeqCst);
    if !old.is_null() {
        let table = &**old.cast::<*const Callback>();
        (table.release)(old);
    }
}
unsafe extern "system" fn set_handler(_: Ptr, handler: Ptr) -> i32 {
    replace(&HANDLER, handler);
    0
}
#[repr(C)]
struct EditHandler {
    base: Callback,
    begin: unsafe extern "system" fn(Ptr, u32) -> i32,
    perform: unsafe extern "system" fn(Ptr, u32, f64) -> i32,
    end: unsafe extern "system" fn(Ptr, u32) -> i32,
}
unsafe fn edit_gain() {
    let handler = HANDLER.load(SeqCst);
    if handler.is_null() {
        return;
    }
    let methods = &**handler.cast::<*const EditHandler>();
    let gain = if get_normalized(null_mut(), 7) >= 0.5 {
        0.25
    } else {
        0.75
    };
    (methods.begin)(handler, 7);
    set_normalized(null_mut(), 7, gain);
    (methods.perform)(handler, 7, gain);
    (methods.end)(handler, 7);
}

// A real HWND child. Its only button can be exercised with BM_CLICK even
// inside a hidden test parent. Every click goes through IComponentHandler.
type Subclass = unsafe extern "system" fn(Ptr, u32, usize, isize, usize, usize) -> isize;
#[link(name = "comctl32")]
extern "system" {
    fn SetWindowSubclass(window: Ptr, callback: Subclass, id: usize, data: usize) -> i32;
    fn RemoveWindowSubclass(window: Ptr, callback: Subclass, id: usize) -> i32;
    fn DefSubclassProc(window: Ptr, msg: u32, w: usize, l: isize) -> isize;
}
#[link(name = "user32")]
extern "system" {
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Ptr,
        menu: Ptr,
        instance: Ptr,
        param: Ptr,
    ) -> Ptr;
    fn DestroyWindow(window: Ptr) -> i32;
    fn SetWindowTextW(window: Ptr, text: *const u16) -> i32;
}
unsafe fn update_label() {
    let button = BUTTON.load(SeqCst);
    if button.is_null() {
        return;
    }
    let current = get_normalized(null_mut(), 7);
    let next = if current >= 0.5 { 25 } else { 75 };
    let label: Vec<u16> = format!("Gain {:.0} %   →   {next} %\0", 100.0 * current)
        .encode_utf16()
        .collect();
    SetWindowTextW(button, label.as_ptr());
}
unsafe extern "system" fn button_proc(
    window: Ptr,
    msg: u32,
    w: usize,
    l: isize,
    _: usize,
    _: usize,
) -> isize {
    match msg {
        0x00f5 => {
            edit_gain();
            return 0;
        } // BM_CLICK
        0x0202 => edit_gain(),              // WM_LBUTTONUP
        0x0101 if w == 0x20 => edit_gain(), // WM_KEYUP, space
        0x0082 => {
            BUTTON.store(null_mut(), SeqCst);
            RemoveWindowSubclass(window, button_proc, 1);
        }
        _ => {}
    }
    DefSubclassProc(window, msg, w, l)
}
unsafe extern "system" fn create_view(_: Ptr, name: *const u8) -> Ptr {
    if name.is_null() || CStr::from_ptr(name.cast()).to_bytes() != b"editor" {
        return null_mut();
    }
    let ptr = addr_of!(VIEW) as Ptr;
    retain(ptr);
    ptr
}
unsafe extern "system" fn supports_platform(_: Ptr, name: *const u8) -> i32 {
    i32::from(name.is_null() || CStr::from_ptr(name.cast()).to_bytes() != b"HWND")
}
unsafe extern "system" fn attach(this: Ptr, parent: Ptr, platform: *const u8) -> i32 {
    if parent.is_null()
        || supports_platform(this, platform) != 0
        || !BUTTON.load(SeqCst).is_null()
        || FRAME.load(SeqCst).is_null()
        || HANDLER.load(SeqCst).is_null()
    {
        return 1;
    }
    let class: Vec<u16> = "BUTTON\0".encode_utf16().collect();
    let child = CreateWindowExW(
        0,
        class.as_ptr(),
        std::ptr::null(),
        0x50010000,
        16,
        20,
        288,
        80,
        parent,
        null_mut(),
        null_mut(),
        null_mut(),
    );
    if child.is_null() {
        return 1;
    }
    if SetWindowSubclass(child, button_proc, 1, 0) == 0 {
        DestroyWindow(child);
        return 1;
    }
    BUTTON.store(child, SeqCst);
    update_label();
    0
}
unsafe extern "system" fn remove(_: Ptr) -> i32 {
    let child = BUTTON.swap(null_mut(), SeqCst);
    if !child.is_null() {
        RemoveWindowSubclass(child, button_proc, 1);
        DestroyWindow(child);
    }
    0
}
extern "system" fn wheel(_: Ptr, _: f32) -> i32 {
    1
}
extern "system" fn key(_: Ptr, _: u16, _: i16, _: i16) -> i32 {
    1
}
unsafe extern "system" fn get_size(_: Ptr, out: *mut [i32; 4]) -> i32 {
    if out.is_null() {
        return 1;
    }
    out.write([0, 0, 320, 120]);
    0
}
extern "system" fn on_size(_: Ptr, _: *mut [i32; 4]) -> i32 {
    0
}
extern "system" fn focus(_: Ptr, _: u8) -> i32 {
    0
}
unsafe extern "system" fn set_frame(_: Ptr, frame: Ptr) -> i32 {
    replace(&FRAME, frame);
    0
}
extern "system" fn can_resize(_: Ptr) -> i32 {
    1
}
unsafe extern "system" fn constrain(this: Ptr, out: *mut [i32; 4]) -> i32 {
    get_size(this, out)
}
