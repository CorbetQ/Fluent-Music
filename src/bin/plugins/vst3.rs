//! Windows x64, stereo effects and instruments with a native editor.
//! ABI references: https://github.com/steinbergmedia/vst3_pluginterfaces
//! base/{funknown,ipluginbase}.h and vst/{ivstcomponent,ivstaudioprocessor,
//! ivsthostapplication,ivstparameterchanges,ivstprocesscontext,ivstevents,
//! ivsteditcontroller,ivstmessage}.h and gui/iplugview.h.
//! The bridge keeps Library mapped until this effect and all its COM refs drop.

use super::{Effect, Event, Library, Param};
use std::ffi::c_void;
use std::mem::{size_of, transmute};
use std::ptr::{addr_of, null_mut};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};

type Ptr = *mut c_void;
type Id = [u8; 16];
type DllHook = unsafe extern "system" fn() -> bool;
type RefCount = unsafe extern "system" fn(Ptr) -> u32;
type Create = unsafe extern "system" fn(Ptr, *const Id, *const Id, *mut Ptr) -> i32;
type Enable = unsafe extern "system" fn(Ptr, u8) -> i32;
const NO_INTERFACE: i32 = 0x80004002u32 as i32;
const NOT_IMPLEMENTED: i32 = 0x80004001u32 as i32;
const AUDIO: i32 = 0;
const INPUT: i32 = 0;
const OUTPUT: i32 = 1;
const STEREO: u64 = 3;
const REALTIME: i32 = 0;
const SAMPLE32: i32 = 0;

// The first three fields of a Windows GUID are little endian.
const fn guid(value: u128) -> Id {
    let b = value.to_be_bytes();
    [
        b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9], b[10], b[11], b[12], b[13],
        b[14], b[15],
    ]
}
const UNKNOWN: Id = guid(0x00000000_00000000_C0000000_00000046);
const COMPONENT: Id = guid(0xE831FF31_F2D54301_928EBBEE_25697802);
const PROCESSOR: Id = guid(0x42043F99_B7DA453C_A569E79D_9AAEC33D);
const HOST: u128 = 0x58E595CC_DB2D4969_8B6AAF8C_36A664E5;
const PARAMETERS: u128 = 0xA4779663_0BB64A56_B44384A8_466FEB9D;
const PARAM_QUEUE: u128 = 0x01263A18_ED074F6F_98C9D356_4686F9BA;
const EVENT_LIST: u128 = 0x3A2C4214_346349FE_B2C4F397_B9695A44;
const HANDLER: u128 = 0x93A0BEA3_0BD045DB_8E890B0C_C1E46AC6;
const FRAME: u128 = 0x367FAF01_AFA94693_8D4DA2A0_ED0882A3;
const STREAM: u128 = 0xC3BF6EA2_30994752_9B6BF990_1EE33E9B;
const CONTROLLER: Id = guid(0xDCD7BBE3_7742448D_A874AACC_979C759E);
const CONNECTION: Id = guid(0x70A4156F_6E6E4026_989148BF_AA60D8D1);
const MIDI: i32 = 1;
const MAX_PARAMS: usize = 2048;
const MAX_EVENTS: usize = 4096;

// Tables are prefixes of the corresponding SDK interfaces. Unused slots
// occupy one pointer each and are never called.
#[repr(C)]
struct Unknown {
    query: unsafe extern "system" fn(Ptr, *const Id, *mut Ptr) -> i32,
    add_ref: RefCount,
    release: RefCount,
}

#[repr(C)]
struct Factory {
    base: Unknown,
    factory_info: usize,
    count: unsafe extern "system" fn(Ptr) -> i32,
    info: unsafe extern "system" fn(Ptr, i32, *mut ClassInfo) -> i32,
    create: Create,
}

#[repr(C)]
struct ClassInfo {
    id: Id,
    cardinality: i32,
    category: [u8; 32],
    name: [u8; 64],
}

#[repr(C)]
struct Component {
    base: Unknown,
    initialize: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    terminate: unsafe extern "system" fn(Ptr) -> i32,
    controller_id: unsafe extern "system" fn(Ptr, *mut Id) -> i32,
    io_mode: usize,
    bus_count: unsafe extern "system" fn(Ptr, i32, i32) -> i32,
    bus_info: unsafe extern "system" fn(Ptr, i32, i32, i32, *mut BusInfo) -> i32,
    routing_info: usize,
    activate_bus: unsafe extern "system" fn(Ptr, i32, i32, i32, u8) -> i32,
    set_active: Enable,
    set_state: usize,
    get_state: unsafe extern "system" fn(Ptr, Ptr) -> i32,
}

#[repr(C)]
struct BusInfo {
    media: i32,
    direction: i32,
    channels: i32,
    name: [u16; 128],
    kind: i32,
    flags: u32,
}

#[repr(C)]
struct Processor {
    base: Unknown,
    arrange: unsafe extern "system" fn(Ptr, *mut u64, i32, *mut u64, i32) -> i32,
    arrangement: unsafe extern "system" fn(Ptr, i32, i32, *mut u64) -> i32,
    supports: unsafe extern "system" fn(Ptr, i32) -> i32,
    latency: usize,
    setup: unsafe extern "system" fn(Ptr, *mut Setup) -> i32,
    set_processing: Enable,
    process: unsafe extern "system" fn(Ptr, *mut Data) -> i32,
}

#[repr(C)]
struct Setup {
    mode: i32,
    format: i32,
    max_frames: i32,
    rate: f64,
}

#[repr(C)]
struct AudioBus {
    channels: i32,
    silent: u64,
    samples: *mut *mut f32,
}

#[derive(Default)]
#[repr(C)]
struct Context {
    flags: u32,
    rate: f64,
    position: i64,
    system_time: i64,
    continuous: i64,
    position_music: f64,
    bar: f64,
    cycle_start: f64,
    cycle_end: f64,
    tempo: f64,
    numerator: i32,
    denominator: i32,
    chord: [u16; 2],
    smpte_offset: i32,
    frame_rate: [u32; 2],
    next_clock: i32,
}

#[repr(C)]
struct Data {
    mode: i32,
    format: i32,
    frames: i32,
    num_inputs: i32,
    num_outputs: i32,
    inputs: *mut AudioBus,
    outputs: *mut AudioBus,
    input_parameters: Ptr,
    output_parameters: Ptr,
    input_events: Ptr,
    output_events: Ptr,
    context: *mut Context,
}

const _: () = {
    assert!(size_of::<ClassInfo>() == 116);
    assert!(size_of::<BusInfo>() == 276);
    assert!(size_of::<Setup>() == 24);
    assert!(size_of::<AudioBus>() == 24);
    assert!(size_of::<Context>() == 112);
    assert!(size_of::<Data>() == 80);
};

#[repr(C)]
struct HostApplication {
    base: Unknown,
    name: unsafe extern "system" fn(Ptr, *mut u16) -> i32,
    create: Create,
}

// The bridge owns these objects throughout their respective SDK lifetimes.
// Process callbacks are borrowed only until IAudioProcessor::process returns.
static APPLICATION: &HostApplication = &HostApplication {
    base: callback::<HOST>(),
    name: host_name,
    create: unsupported,
};
const fn callback<const IID: u128>() -> Unknown {
    Unknown {
        query: query::<IID>,
        add_ref: keep,
        release: keep,
    }
}
unsafe extern "system" fn keep(_: Ptr) -> u32 {
    1
}
unsafe extern "system" fn query<const IID: u128>(this: Ptr, id: *const Id, out: *mut Ptr) -> i32 {
    if out.is_null() {
        return NO_INTERFACE;
    }
    *out = null_mut();
    if id.is_null() || (*id != UNKNOWN && *id != guid(IID)) {
        return NO_INTERFACE;
    }
    *out = this;
    0
}
unsafe extern "system" fn host_name(_: Ptr, out: *mut u16) -> i32 {
    if out.is_null() {
        return 1;
    }
    for (i, c) in "Fluent Music\0".encode_utf16().enumerate() {
        out.add(i).write(c);
    }
    0
}
unsafe extern "system" fn unsupported(_: Ptr, _: *const Id, _: *const Id, out: *mut Ptr) -> i32 {
    if !out.is_null() {
        *out = null_mut();
    }
    NO_INTERFACE
}
fn check(code: i32, method: &str) -> Result<(), String> {
    if code == 0 {
        Ok(())
    } else {
        Err(format!("VST3 · {method} a échoué (0x{code:08X})"))
    }
}

// One owned reference. Only construct from a successful factory or query
// call. The pointer may differ across interfaces of the same C++ object.
struct Interface<T> {
    ptr: Ptr,
    table: *const T,
}
impl<T> Interface<T> {
    unsafe fn owned(ptr: Ptr) -> Result<Self, String> {
        if ptr.is_null() {
            return Err("VST3 · interface absente".into());
        }
        let table = *ptr.cast::<*const T>();
        if table.is_null() {
            return Err("VST3 · table d’interface absente".into());
        }
        Ok(Self { ptr, table })
    }
    fn methods(&self) -> &T {
        unsafe { &*self.table }
    }
}
impl<T> Drop for Interface<T> {
    fn drop(&mut self) {
        unsafe {
            ((*self.table.cast::<Unknown>()).release)(self.ptr);
        }
    }
}

impl<T> Interface<T> {
    unsafe fn query<U>(&self, id: &Id) -> Option<Interface<U>> {
        let mut raw = null_mut();
        if ((*self.table.cast::<Unknown>()).query)(self.ptr, id, &mut raw) != 0 {
            return None;
        }
        Interface::<U>::owned(raw).ok()
    }
}

// VST event payloads differ between note-on and note-off. The largest
// payload in the SDK union is 24 bytes on Windows x64, aligned to 8 bytes.
#[repr(C)]
#[derive(Clone, Copy)]
struct NoteOn {
    channel: i16,
    pitch: i16,
    tuning: f32,
    velocity: f32,
    length: i32,
    id: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct NoteOff {
    channel: i16,
    pitch: i16,
    velocity: f32,
    id: i32,
    tuning: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
union Payload {
    on: NoteOn,
    off: NoteOff,
    storage: [u64; 3],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct NativeEvent {
    bus: i32,
    offset: i32,
    ppq: f64,
    flags: u16,
    kind: u16,
    payload: Payload,
}
const _: () = assert!(size_of::<NativeEvent>() == 48);

#[repr(C)]
struct EventMethods {
    base: Unknown,
    count: unsafe extern "system" fn(Ptr) -> i32,
    get: unsafe extern "system" fn(Ptr, i32, *mut NativeEvent) -> i32,
    add: unsafe extern "system" fn(Ptr, *const NativeEvent) -> i32,
}
#[repr(C)]
struct Events {
    table: &'static EventMethods,
    notes: Vec<NativeEvent>,
    held: [bool; 128],
}
impl Events {
    fn new() -> Self {
        Self {
            table: const {
                &EventMethods {
                    base: callback::<EVENT_LIST>(),
                    count: Self::count,
                    get: Self::get,
                    add: Self::add,
                }
            },
            notes: Vec::with_capacity(MAX_EVENTS * 2 + 128),
            held: [false; 128],
        }
    }
    unsafe extern "system" fn count(this: Ptr) -> i32 {
        (*this.cast::<Self>()).notes.len() as i32
    }
    unsafe extern "system" fn get(this: Ptr, index: i32, out: *mut NativeEvent) -> i32 {
        let events = &*this.cast::<Self>();
        if let (Some(note), false) = (events.notes.get(index as usize), out.is_null()) {
            out.write(*note);
            return 0;
        }
        1
    }
    unsafe extern "system" fn add(_: Ptr, _: *const NativeEvent) -> i32 {
        NOT_IMPLEMENTED
    }
    fn note(&mut self, offset: i32, pitch: i16, velocity: f32, on: bool) {
        let payload = if on {
            Payload {
                on: NoteOn {
                    channel: 0,
                    pitch,
                    tuning: 0.0,
                    velocity,
                    length: 0,
                    id: -1,
                },
            }
        } else {
            Payload {
                off: NoteOff {
                    channel: 0,
                    pitch,
                    velocity,
                    id: -1,
                    tuning: 0.0,
                },
            }
        };
        self.held[pitch as usize] = on;
        self.notes.push(NativeEvent {
            bus: 0,
            offset,
            ppq: 0.0,
            flags: 0,
            kind: u16::from(!on),
            payload,
        });
    }
    fn push(&mut self, e: Event) {
        let offset = e.offset as i32;
        match e.kind {
            1 | 2 if e.id < 128 => {
                let on = e.kind == 1 && e.value > 0.0;
                if on && self.held[e.id as usize] {
                    self.note(offset, e.id as i16, 0.0, false);
                }
                self.note(offset, e.id as i16, e.value as f32, on);
            }
            4 => {
                for pitch in 0..128 {
                    if self.held[pitch] {
                        self.note(offset, pitch as i16, 0.0, false);
                    }
                }
            }
            _ => {}
        }
    }
}

#[repr(C)]
struct QueueMethods {
    base: Unknown,
    id: unsafe extern "system" fn(Ptr) -> u32,
    count: unsafe extern "system" fn(Ptr) -> i32,
    get: unsafe extern "system" fn(Ptr, i32, *mut i32, *mut f64) -> i32,
    add: unsafe extern "system" fn(Ptr, i32, f64, *mut i32) -> i32,
}
#[repr(C)]
struct Queue {
    table: &'static QueueMethods,
    id: u32,
    frames: i32,
    writable: bool,
    points: Vec<(i32, f64)>,
}
impl Queue {
    fn new() -> Self {
        Self {
            table: const {
                &QueueMethods {
                    base: callback::<PARAM_QUEUE>(),
                    id: Self::id,
                    count: Self::count,
                    get: Self::get,
                    add: Self::add,
                }
            },
            id: 0,
            frames: 0,
            writable: false,
            points: Vec::new(),
        }
    }
    // A second value for the same sample replaces the first. The SDK
    // requires an ordered queue even if the caller submits unsorted points.
    fn put(&mut self, offset: i32, value: f64) -> Option<i32> {
        if offset < 0 || offset >= self.frames || !value.is_finite() {
            return None;
        }
        let value = value.clamp(0.0, 1.0);
        let index = match self.points.binary_search_by_key(&offset, |p| p.0) {
            Ok(i) => {
                self.points[i].1 = value;
                i
            }
            Err(i) if self.points.len() < MAX_EVENTS => {
                self.points.insert(i, (offset, value));
                i
            }
            Err(_) => return None,
        };
        Some(index as i32)
    }
    unsafe extern "system" fn id(this: Ptr) -> u32 {
        (*this.cast::<Self>()).id
    }
    unsafe extern "system" fn count(this: Ptr) -> i32 {
        (*this.cast::<Self>()).points.len() as i32
    }
    unsafe extern "system" fn get(this: Ptr, index: i32, offset: *mut i32, value: *mut f64) -> i32 {
        let q = &*this.cast::<Self>();
        if offset.is_null() || value.is_null() {
            return 1;
        }
        if let Some(&(o, v)) = q.points.get(index as usize) {
            *offset = o;
            *value = v;
            return 0;
        }
        1
    }
    unsafe extern "system" fn add(this: Ptr, offset: i32, value: f64, index: *mut i32) -> i32 {
        let q = &mut *this.cast::<Self>();
        if !q.writable || index.is_null() {
            return 1;
        }
        if let Some(i) = q.put(offset, value) {
            *index = i;
            return 0;
        }
        1
    }
}
#[repr(C)]
struct ParameterMethods {
    base: Unknown,
    count: unsafe extern "system" fn(Ptr) -> i32,
    get: unsafe extern "system" fn(Ptr, i32) -> Ptr,
    add: unsafe extern "system" fn(Ptr, *const u32, *mut i32) -> Ptr,
}
#[repr(C)]
struct Changes {
    table: &'static ParameterMethods,
    // These queue addresses stay stable for the whole block, including
    // when the processor requests more output queues.
    queues: Vec<Queue>,
    used: usize,
    frames: i32,
    writable: bool,
}
impl Changes {
    fn new(writable: bool) -> Self {
        let mut queues: Vec<_> = (0..MAX_PARAMS).map(|_| Queue::new()).collect();
        for q in &mut queues[..64] {
            q.points.reserve(16);
        }
        Self {
            table: const {
                &ParameterMethods {
                    base: callback::<PARAMETERS>(),
                    count: Self::count,
                    get: Self::get,
                    add: Self::add,
                }
            },
            queues,
            used: 0,
            frames: 0,
            writable,
        }
    }
    fn reset(&mut self, n: usize) {
        self.used = 0;
        self.frames = n as i32;
    }
    fn queue(&mut self, id: u32) -> Option<usize> {
        if let Some(i) = self.queues[..self.used].iter().position(|q| q.id == id) {
            return Some(i);
        }
        let i = self.used;
        let q = self.queues.get_mut(i)?;
        q.points.clear();
        q.id = id;
        q.frames = self.frames;
        q.writable = self.writable;
        self.used += 1;
        Some(i)
    }
    fn put(&mut self, id: u32, offset: i32, value: f64) -> Result<(), String> {
        if let Some(i) = self.queue(id) {
            if self.queues[i].put(offset, value).is_some() {
                return Ok(());
            }
        }
        Err("VST3 · trop de paramètres ou point invalide".into())
    }
    unsafe extern "system" fn count(this: Ptr) -> i32 {
        (*this.cast::<Self>()).used as i32
    }
    unsafe extern "system" fn get(this: Ptr, index: i32) -> Ptr {
        let c = &mut *this.cast::<Self>();
        if (index as usize) < c.used {
            c.queues.as_mut_ptr().add(index as usize).cast()
        } else {
            null_mut()
        }
    }
    unsafe extern "system" fn add(this: Ptr, id: *const u32, index: *mut i32) -> Ptr {
        let c = &mut *this.cast::<Self>();
        if !c.writable || id.is_null() || index.is_null() {
            return null_mut();
        }
        let Some(i) = c.queue(*id) else {
            return null_mut();
        };
        *index = i as i32;
        c.queues.as_mut_ptr().add(i).cast()
    }
}

// The controller can be a second interface on IComponent or an independent
// factory class. Only the latter is initialized and terminated separately.
#[repr(C)]
struct Controller {
    base: Unknown,
    initialize: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    terminate: unsafe extern "system" fn(Ptr) -> i32,
    component_state: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    set_state: usize,
    get_state: usize,
    count: unsafe extern "system" fn(Ptr) -> i32,
    info: unsafe extern "system" fn(Ptr, i32, *mut ParameterInfo) -> i32,
    conversions: [usize; 4],
    get: unsafe extern "system" fn(Ptr, u32) -> f64,
    set: unsafe extern "system" fn(Ptr, u32, f64) -> i32,
    handler: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    view: unsafe extern "system" fn(Ptr, *const u8) -> Ptr,
}
#[repr(C)]
struct ParameterInfo {
    id: u32,
    title: [u16; 128],
    short_title: [u16; 128],
    units: [u16; 128],
    steps: i32,
    default_value: f64,
    unit: i32,
    flags: i32,
}
const _: () = assert!(size_of::<ParameterInfo>() == 792);
#[repr(C)]
struct Connection {
    base: Unknown,
    connect: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    disconnect: unsafe extern "system" fn(Ptr, Ptr) -> i32,
}
struct Links(Interface<Connection>, Interface<Connection>);
impl Links {
    unsafe fn connect(
        component: &Interface<Component>,
        ctrl: &Interface<Controller>,
    ) -> Option<Self> {
        let c = component.query::<Connection>(&CONNECTION)?;
        let e = ctrl.query::<Connection>(&CONNECTION)?;
        if (c.methods().connect)(c.ptr, e.ptr) != 0 {
            return None;
        }
        if (e.methods().connect)(e.ptr, c.ptr) != 0 {
            (c.methods().disconnect)(c.ptr, e.ptr);
            return None;
        }
        Some(Self(c, e))
    }
}
impl Drop for Links {
    fn drop(&mut self) {
        unsafe {
            (self.1.methods().disconnect)(self.1.ptr, self.0.ptr);
            (self.0.methods().disconnect)(self.0.ptr, self.1.ptr);
        }
    }
}

// Bounded, memory-only IBStream for initial processor -> controller sync.
// It is used only while loading, never while processing audio.
#[repr(C)]
struct StreamMethods {
    base: Unknown,
    read: unsafe extern "system" fn(Ptr, Ptr, i32, *mut i32) -> i32,
    write: unsafe extern "system" fn(Ptr, Ptr, i32, *mut i32) -> i32,
    seek: unsafe extern "system" fn(Ptr, i64, i32, *mut i64) -> i32,
    tell: unsafe extern "system" fn(Ptr, *mut i64) -> i32,
}
#[repr(C)]
struct Stream {
    table: &'static StreamMethods,
    data: Vec<u8>,
    pos: usize,
}
impl Stream {
    const LIMIT: usize = 16 * 1024 * 1024;
    unsafe fn sync(component: &Interface<Component>, ctrl: &Interface<Controller>) {
        let mut s = Self {
            table: const {
                &StreamMethods {
                    base: callback::<STREAM>(),
                    read: Self::read,
                    write: Self::write,
                    seek: Self::seek,
                    tell: Self::tell,
                }
            },
            data: Vec::new(),
            pos: 0,
        };
        if (component.methods().get_state)(component.ptr, std::ptr::from_mut(&mut s).cast()) == 0 {
            s.pos = 0;
            (ctrl.methods().component_state)(ctrl.ptr, std::ptr::from_mut(&mut s).cast());
        }
    }
    unsafe extern "system" fn read(this: Ptr, buf: Ptr, n: i32, out: *mut i32) -> i32 {
        let s = &mut *this.cast::<Self>();
        if !out.is_null() {
            *out = 0;
        }
        if n < 0 || buf.is_null() {
            return 1;
        }
        let count = (n as usize).min(s.data.len().saturating_sub(s.pos));
        if count > 0 {
            std::ptr::copy_nonoverlapping(s.data.as_ptr().add(s.pos), buf.cast(), count);
            s.pos += count;
        }
        if !out.is_null() {
            *out = count as i32;
        }
        i32::from(count != n as usize)
    }
    unsafe extern "system" fn write(this: Ptr, buf: Ptr, n: i32, out: *mut i32) -> i32 {
        let s = &mut *this.cast::<Self>();
        if !out.is_null() {
            *out = 0;
        }
        if n < 0 || buf.is_null() || s.pos + n as usize > Self::LIMIT {
            return 1;
        }
        let end = s.pos + n as usize;
        if s.data.len() < end {
            s.data.resize(end, 0);
        }
        std::ptr::copy_nonoverlapping(buf.cast(), s.data.as_mut_ptr().add(s.pos), n as usize);
        s.pos = end;
        if !out.is_null() {
            *out = n;
        }
        0
    }
    unsafe extern "system" fn seek(this: Ptr, pos: i64, mode: i32, out: *mut i64) -> i32 {
        let s = &mut *this.cast::<Self>();
        let origin = match mode {
            0 => 0,
            1 => s.pos,
            2 => s.data.len(),
            _ => return 1,
        };
        let end = pos.saturating_add(origin as i64);
        if !(0..=Self::LIMIT as i64).contains(&end) {
            return 1;
        }
        s.pos = end as usize;
        if !out.is_null() {
            *out = end;
        }
        0
    }
    unsafe extern "system" fn tell(this: Ptr, out: *mut i64) -> i32 {
        if out.is_null() {
            return 1;
        }
        *out = (*this.cast::<Self>()).pos as i64;
        0
    }
}

fn remember(list: &mut Vec<(u32, f64)>, id: u32, value: f64) {
    if !value.is_finite() {
        return;
    }
    let v = value.clamp(0.0, 1.0);
    if let Some(entry) = list.iter_mut().find(|e| e.0 == id) {
        entry.1 = v;
    } else if list.len() < MAX_PARAMS {
        list.push((id, v));
    }
}
#[repr(C)]
struct HandlerMethods {
    base: Unknown,
    begin: unsafe extern "system" fn(Ptr, u32) -> i32,
    edit: unsafe extern "system" fn(Ptr, u32, f64) -> i32,
    end: unsafe extern "system" fn(Ptr, u32) -> i32,
    restart: unsafe extern "system" fn(Ptr, i32) -> i32,
}
#[repr(C)]
struct Handler {
    table: &'static HandlerMethods,
    pending: Mutex<Vec<(u32, f64)>>,
    refresh: AtomicBool,
}
impl Handler {
    fn new() -> Self {
        Self {
            table: const {
                &HandlerMethods {
                    base: callback::<HANDLER>(),
                    begin: Self::gesture,
                    edit: Self::edit,
                    end: Self::gesture,
                    restart: Self::restart,
                }
            },
            pending: Mutex::new(Vec::with_capacity(MAX_PARAMS)),
            refresh: AtomicBool::new(false),
        }
    }
    unsafe extern "system" fn gesture(_: Ptr, _: u32) -> i32 {
        0
    }
    unsafe extern "system" fn edit(this: Ptr, id: u32, value: f64) -> i32 {
        if !value.is_finite() {
            return 1;
        }
        let handler = &*this.cast::<Self>();
        let Ok(mut pending) = handler.pending.try_lock() else {
            return 1;
        };
        remember(&mut pending, id, value);
        0
    }
    unsafe extern "system" fn restart(this: Ptr, flags: i32) -> i32 {
        if flags & (1 << 2) != 0 {
            (*this.cast::<Self>())
                .refresh
                .store(true, Ordering::Release);
            return 0;
        }
        NOT_IMPLEMENTED
    }
}
struct Control {
    editor: Option<Editor>,
    links: Option<Links>,
    ctrl: Interface<Controller>,
    handler: Box<Handler>,
    separate: bool,
}
impl Control {
    unsafe fn open(factory: &Interface<Factory>, component: &Interface<Component>) -> Option<Self> {
        let (ctrl, separate) = if let Some(ctrl) = component.query::<Controller>(&CONTROLLER) {
            (ctrl, false)
        } else {
            let mut id = [0; 16];
            if (component.methods().controller_id)(component.ptr, &mut id) != 0 {
                return None;
            }
            let mut raw = null_mut();
            if (factory.methods().create)(factory.ptr, &id, &CONTROLLER, &mut raw) != 0 {
                return None;
            }
            let ctrl = Interface::<Controller>::owned(raw).ok()?;
            if (ctrl.methods().initialize)(ctrl.ptr, addr_of!(APPLICATION) as Ptr) != 0 {
                return None;
            }
            (ctrl, true)
        };
        let handler = Box::new(Handler::new());
        (ctrl.methods().handler)(ctrl.ptr, std::ptr::from_ref(&*handler) as Ptr);
        let links = if separate {
            let links = Links::connect(component, &ctrl);
            Stream::sync(component, &ctrl);
            links
        } else {
            None
        };
        Some(Self {
            editor: None,
            links,
            ctrl,
            handler,
            separate,
        })
    }
    fn parameters(&self) -> Vec<Param> {
        let c = &self.ctrl;
        let mut result = Vec::new();
        unsafe {
            let count = (c.methods().count)(c.ptr).clamp(0, 65536);
            for index in 0..count {
                let mut info: ParameterInfo = std::mem::zeroed();
                if (c.methods().info)(c.ptr, index, &mut info) != 0 || info.flags & (2 | 16) != 0 {
                    continue;
                }
                let id = info.id;
                let value = (c.methods().get)(c.ptr, id);
                if !value.is_finite() {
                    continue;
                }
                let n = info.title.iter().position(|&x| x == 0).unwrap_or(128);
                let mut name = String::from_utf16_lossy(&info.title[..n]);
                if name.is_empty() {
                    name = format!("Paramètre {id}");
                }
                result.push(Param {
                    id,
                    name,
                    value: value.clamp(0.0, 1.0),
                });
                if result.len() >= MAX_PARAMS {
                    break;
                }
            }
        }
        result
    }
    fn update(&self, id: u32, value: f64) {
        unsafe {
            (self.ctrl.methods().set)(self.ctrl.ptr, id, value);
        }
    }
}
impl Drop for Control {
    fn drop(&mut self) {
        self.editor.take();
        self.links.take();
        unsafe {
            (self.ctrl.methods().handler)(self.ctrl.ptr, null_mut());
            if self.separate {
                (self.ctrl.methods().terminate)(self.ctrl.ptr);
            }
        }
    }
}

// IPlugView is created and destroyed on the bridge's window thread.
#[repr(C)]
#[derive(Default, Copy, Clone)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
impl Rect {
    fn size(self) -> Option<(u32, u32)> {
        let w = self.right.checked_sub(self.left)?;
        let h = self.bottom.checked_sub(self.top)?;
        if (1..=8192).contains(&w) && (1..=8192).contains(&h) {
            Some((w as u32, h as u32))
        } else {
            None
        }
    }
}
#[repr(C)]
struct PlugView {
    base: Unknown,
    supports: unsafe extern "system" fn(Ptr, *const u8) -> i32,
    attach: unsafe extern "system" fn(Ptr, Ptr, *const u8) -> i32,
    remove: unsafe extern "system" fn(Ptr) -> i32,
    wheel: usize,
    key_down: usize,
    key_up: usize,
    get_size: unsafe extern "system" fn(Ptr, *mut Rect) -> i32,
    on_size: unsafe extern "system" fn(Ptr, *mut Rect) -> i32,
    focus: usize,
    set_frame: unsafe extern "system" fn(Ptr, Ptr) -> i32,
}
#[repr(C)]
struct FrameMethods {
    base: Unknown,
    resize: unsafe extern "system" fn(Ptr, Ptr, *mut Rect) -> i32,
}
#[repr(C)]
struct Frame {
    table: &'static FrameMethods,
    parent: Ptr,
    view: Ptr,
    resizing: AtomicBool,
}
#[link(name = "user32")]
extern "system" {
    fn GetClientRect(hwnd: Ptr, rect: *mut Rect) -> i32;
    fn GetWindowRect(hwnd: Ptr, rect: *mut Rect) -> i32;
    fn SetWindowPos(
        hwnd: Ptr,
        after: Ptr,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
}
impl Frame {
    unsafe extern "system" fn resize(this: Ptr, view: Ptr, size: *mut Rect) -> i32 {
        let frame = &*this.cast::<Self>();
        if view != frame.view || size.is_null() {
            return 1;
        }
        let Some((w, h)) = (*size).size() else {
            return 1;
        };
        if frame.resizing.swap(true, Ordering::AcqRel) {
            return 1;
        }
        let mut outer = Rect::default();
        let mut inner = Rect::default();
        let mut status = 1;
        if GetWindowRect(frame.parent, &mut outer) != 0
            && GetClientRect(frame.parent, &mut inner) != 0
        {
            let width = w as i32 + (outer.right - outer.left) - (inner.right - inner.left);
            let height = h as i32 + (outer.bottom - outer.top) - (inner.bottom - inner.top);
            // SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE
            if SetWindowPos(frame.parent, null_mut(), 0, 0, width, height, 0x16) != 0 {
                let table = *view.cast::<*const PlugView>();
                status = ((*table).on_size)(view, size);
            }
        }
        frame.resizing.store(false, Ordering::Release);
        status
    }
}
struct Editor {
    view: Interface<PlugView>,
    _frame: Box<Frame>,
    attached: bool,
}
impl Editor {
    unsafe fn open(
        ctrl: &Interface<Controller>,
        parent: Ptr,
    ) -> Result<(Self, (u32, u32)), String> {
        if parent.is_null() {
            return Err("VST3 · fenêtre parente absente".into());
        }
        let raw = (ctrl.methods().view)(ctrl.ptr, b"editor\0".as_ptr());
        if raw.is_null() {
            return Err("VST3 · aucun éditeur natif".into());
        }
        let view = Interface::<PlugView>::owned(raw)?;
        let hwnd = b"HWND\0".as_ptr();
        check((view.methods().supports)(raw, hwnd), "éditeur Windows")?;
        let frame = Box::new(Frame {
            table: const {
                &FrameMethods {
                    base: callback::<FRAME>(),
                    resize: Frame::resize,
                }
            },
            parent,
            view: raw,
            resizing: AtomicBool::new(false),
        });
        let mut editor = Self {
            view,
            _frame: frame,
            attached: false,
        };
        let methods = editor.view.methods();
        let status = (methods.set_frame)(raw, std::ptr::from_ref(&*editor._frame) as Ptr);
        if status != NOT_IMPLEMENTED {
            check(status, "IPlugView.setFrame")?;
        }
        let mut rect = Rect::default();
        (methods.get_size)(raw, &mut rect);
        check((methods.attach)(raw, parent, hwnd), "IPlugView.attached")?;
        editor.attached = true;
        (methods.get_size)(raw, &mut rect);
        let size = rect.size().ok_or("VST3 · taille de l’éditeur invalide")?;
        Ok((editor, size))
    }
}
impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            if self.attached {
                (self.view.methods().remove)(self.view.ptr);
            }
            (self.view.methods().set_frame)(self.view.ptr, null_mut());
        }
    }
}

// Drop guards cover unsuccessful initialization and unsupported classes as
// well as normal teardown. ExitDll must run after releasing the factory.
struct Module(Option<DllHook>);
impl Drop for Module {
    fn drop(&mut self) {
        if let Some(exit) = self.0 {
            unsafe {
                exit();
            }
        }
    }
}
struct Initialized(Interface<Component>);
impl Drop for Initialized {
    fn drop(&mut self) {
        unsafe {
            (self.0.methods().terminate)(self.0.ptr);
        }
    }
}
struct Instance {
    control: Option<Control>,
    processor: Interface<Processor>,
    component: Initialized,
    enabled_buses: Vec<(i32, i32)>,
    midi: bool,
    active: bool,
    processing: bool,
}
impl Drop for Instance {
    fn drop(&mut self) {
        let p = &self.processor;
        let c = &self.component.0;
        unsafe {
            if self.processing {
                (p.methods().set_processing)(p.ptr, 0);
            }
            if self.active {
                (c.methods().set_active)(c.ptr, 0);
            }
            for &(media, dir) in self.enabled_buses.iter().rev() {
                (c.methods().activate_bus)(c.ptr, media, dir, 0, 0);
            }
        }
    }
}

impl Instance {
    unsafe fn start(
        factory: &Interface<Factory>,
        id: &Id,
        rate: u32,
        max: usize,
        instrument: bool,
    ) -> Result<Self, String> {
        let mut raw = null_mut();
        check(
            (factory.methods().create)(factory.ptr, id, &COMPONENT, &mut raw),
            "createInstance",
        )?;
        let component = Interface::<Component>::owned(raw)?;
        check(
            (component.methods().initialize)(component.ptr, addr_of!(APPLICATION) as Ptr),
            "initialize",
        )?;
        let component = Initialized(component);
        let mut raw = null_mut();
        check(
            (component.0.methods().base.query)(component.0.ptr, &PROCESSOR, &mut raw),
            "IAudioProcessor",
        )?;
        let mut instance = Self {
            control: None,
            processor: Interface::owned(raw)?,
            component,
            enabled_buses: Vec::with_capacity(3),
            midi: false,
            active: false,
            processing: false,
        };
        let c = &instance.component.0;
        let p = &instance.processor;
        let bus_count = |dir| (c.methods().bus_count)(c.ptr, AUDIO, dir);
        let ins = i32::from(!instrument);
        if bus_count(INPUT) != ins || bus_count(OUTPUT) != 1 {
            return Err(if instrument {
                "VST3 · instrument sans entrée audio et à une sortie stéréo requis"
            } else {
                "VST3 · un seul bus audio d’entrée et de sortie requis"
            }
            .into());
        }
        instance.midi = (c.methods().bus_count)(c.ptr, MIDI, INPUT) > 0;
        if instrument && !instance.midi {
            return Err("VST3 · instrument sans entrée de notes".into());
        }
        instance.control = Control::open(factory, c);
        check(
            (p.methods().supports)(p.ptr, SAMPLE32),
            "audio flottant 32 bits",
        )?;
        let (mut input, mut output) = (STEREO, STEREO);
        // A plug-in may return kResultFalse while retaining its current
        // layout. Always verify its actual bus configuration afterwards.
        let status = (p.methods().arrange)(
            p.ptr,
            if instrument { null_mut() } else { &mut input },
            ins,
            &mut output,
            1,
        );
        if status != 1 {
            check(status, "setBusArrangements")?;
        }
        let audio_dirs = if instrument {
            &[OUTPUT][..]
        } else {
            &[INPUT, OUTPUT][..]
        };
        for &dir in audio_dirs {
            let mut info: BusInfo = std::mem::zeroed();
            let mut mask = 0;
            check(
                (c.methods().bus_info)(c.ptr, AUDIO, dir, 0, &mut info),
                "getBusInfo",
            )?;
            check(
                (p.methods().arrangement)(p.ptr, dir, 0, &mut mask),
                "getBusArrangement",
            )?;
            if bus_count(dir) != 1
                || mask != STEREO
                || info.channels != 2
                || info.kind != 0
                || info.flags & 2 != 0
            {
                return Err("VST3 · bus principal stéréo gauche/droite requis".into());
            }
        }
        let mut setup = Setup {
            mode: REALTIME,
            format: SAMPLE32,
            max_frames: max as i32,
            rate: rate.into(),
        };
        check((p.methods().setup)(p.ptr, &mut setup), "setupProcessing")?;
        for (media, dir) in audio_dirs
            .iter()
            .map(|&dir| (AUDIO, dir))
            .chain(instance.midi.then_some((MIDI, INPUT)))
        {
            check(
                (c.methods().activate_bus)(c.ptr, media, dir, 0, 1),
                "activateBus",
            )?;
            instance.enabled_buses.push((media, dir));
        }
        check((c.methods().set_active)(c.ptr, 1), "setActive")?;
        instance.active = true;
        // Steinberg's default AudioEffect::setProcessing implementation
        // returns kNotImplemented. The process method is still required.
        let status = (p.methods().set_processing)(p.ptr, 1);
        if status != NOT_IMPLEMENTED {
            check(status, "setProcessing")?;
        }
        instance.processing = true;
        Ok(instance)
    }
}

struct Vst3 {
    // Rust drops fields in declaration order. Keep the module alive last.
    instance: Instance,
    _factory: Interface<Factory>,
    _module: Module,
    name: String,
    rate: f64,
    position: i64,
    out_l: Vec<f32>,
    out_r: Vec<f32>,
    instrument: bool,
    sorted: Vec<(usize, Event)>,
    events: Events,
    input_params: Changes,
    output_params: Changes,
    pending: Vec<(u32, f64)>,
    reported: Vec<(u32, f64)>,
}

fn text(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len())]
}

pub fn load(
    lib: &Library,
    rate: u32,
    max_frames: usize,
    instrument: bool,
) -> Result<Box<dyn Effect>, String> {
    if rate == 0 || !(1..=1_048_576).contains(&max_frames) {
        return Err("VST3 · fréquence ou taille de bloc incorrecte".into());
    }
    unsafe {
        let get: unsafe extern "system" fn() -> Ptr = transmute(lib.symbol(b"GetPluginFactory\0")?);
        if let Ok(raw) = lib.symbol(b"InitDll\0") {
            let init: DllHook = transmute(raw);
            if !init() {
                return Err("VST3 · échec de InitDll".into());
            }
        }
        let module = Module(
            lib.symbol(b"ExitDll\0")
                .ok()
                .map(|p| transmute::<Ptr, DllHook>(p)),
        );
        let factory = Interface::<Factory>::owned(get())?;
        let count = (factory.methods().count)(factory.ptr);
        if !(1..=4096).contains(&count) {
            return Err("VST3 · nombre de classes invalide".into());
        }
        let mut failure = if instrument {
            "VST3 · aucun instrument compatible"
        } else {
            "VST3 · aucun effet audio compatible"
        }
        .to_string();
        for index in 0..count {
            let mut info: ClassInfo = std::mem::zeroed();
            if (factory.methods().info)(factory.ptr, index, &mut info) != 0
                || text(&info.category) != b"Audio Module Class"
            {
                continue;
            }
            let name = String::from_utf8_lossy(text(&info.name)).into_owned();
            match Instance::start(&factory, &info.id, rate, max_frames, instrument) {
                Ok(instance) => {
                    return Ok(Box::new(Vst3 {
                        instance,
                        _factory: factory,
                        _module: module,
                        name,
                        rate: rate.into(),
                        position: 0,
                        out_l: vec![0.0; max_frames],
                        out_r: vec![0.0; max_frames],
                        instrument,
                        events: Events::new(),
                        sorted: Vec::with_capacity(256),
                        input_params: Changes::new(false),
                        output_params: Changes::new(true),
                        pending: Vec::with_capacity(128),
                        reported: Vec::with_capacity(128),
                    }))
                }
                Err(error) => failure = format!("{name} · {error}"),
            }
        }
        Err(failure)
    }
}

impl Vst3 {
    fn collect_edits(&mut self) {
        let Some(c) = self.instance.control.as_ref() else {
            return;
        };
        if c.handler.refresh.swap(false, Ordering::AcqRel) {
            for p in c.parameters() {
                remember(&mut self.pending, p.id, p.value);
                remember(&mut self.reported, p.id, p.value);
            }
        }
        if let Ok(mut edits) = c.handler.pending.try_lock() {
            for (id, value) in edits.drain(..) {
                remember(&mut self.pending, id, value);
                remember(&mut self.reported, id, value);
            }
        }
    }
    fn prepare(&mut self, events: &[Event], frames: usize) -> Result<(), String> {
        if events.len() > MAX_EVENTS {
            return Err("VST3 · trop d’événements".into());
        }
        self.sorted.clear();
        for (i, &e) in events.iter().enumerate() {
            if e.offset as usize >= frames
                || !matches!(e.kind, 1..=4)
                || (e.kind < 3 && e.id > 127)
                || !e.value.is_finite()
            {
                return Err("VST3 · événement invalide".into());
            }
            self.sorted.push((
                i,
                Event {
                    value: e.value.clamp(0.0, 1.0),
                    ..e
                },
            ));
        }
        self.sorted.sort_unstable_by_key(|(i, e)| (e.offset, *i));
        self.collect_edits();
        self.input_params.reset(frames);
        self.output_params.reset(frames);
        self.events.notes.clear();
        for (id, value) in self.pending.drain(..) {
            self.input_params.put(id, 0, value)?;
        }
        for &(_, e) in &self.sorted {
            if e.kind == 3 {
                self.input_params.put(e.id, e.offset as i32, e.value)?;
            } else if self.instance.midi {
                self.events.push(e);
            }
        }
        Ok(())
    }
    fn sync_values(&mut self) {
        // Controllers receive the last sample value. Only GUI and processor
        // changes go back to the host, so automation does not feed back.
        for changes in [&self.input_params, &self.output_params] {
            for q in &changes.queues[..changes.used] {
                if let Some(&(_, value)) = q.points.last() {
                    if let Some(ctrl) = self.instance.control.as_ref() {
                        ctrl.update(q.id, value);
                    }
                    if changes.writable {
                        remember(&mut self.reported, q.id, value);
                    }
                }
            }
        }
    }
}
impl Effect for Vst3 {
    fn changes(&mut self) -> Vec<(u32, f64)> {
        self.collect_edits();
        if self.reported.is_empty() {
            Vec::new()
        } else {
            self.reported.drain(..).collect()
        }
    }
    fn parameters(&mut self) -> Vec<Param> {
        self.instance
            .control
            .as_ref()
            .map(Control::parameters)
            .unwrap_or_default()
    }
    fn editor(&mut self, parent: Ptr) -> Result<(u32, u32), String> {
        let control = self
            .instance
            .control
            .as_mut()
            .ok_or("VST3 · contrôleur absent")?;
        control.editor.take();
        let (editor, size) = unsafe { Editor::open(&control.ctrl, parent) }?;
        control.editor = Some(editor);
        Ok(size)
    }
    fn close_editor(&mut self) {
        if let Some(c) = self.instance.control.as_mut() {
            c.editor.take();
        }
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[Event],
    ) -> Result<(), String> {
        let n = left.len();
        if n != right.len() || n > self.out_l.len() {
            return Err("VST3 · taille de bloc incorrecte".into());
        }
        if n == 0 {
            return Ok(());
        }
        self.prepare(events, n)?;
        self.out_l[..n].fill(0.0);
        self.out_r[..n].fill(0.0);
        let mut input_channels = [left.as_mut_ptr(), right.as_mut_ptr()];
        let mut output_channels = [self.out_l.as_mut_ptr(), self.out_r.as_mut_ptr()];
        let mut input = AudioBus {
            channels: 2,
            silent: 0,
            samples: input_channels.as_mut_ptr(),
        };
        let mut output = AudioBus {
            channels: 2,
            silent: 0,
            samples: output_channels.as_mut_ptr(),
        };
        let mut context = Context {
            flags: (1 << 1) | (1 << 17), // playing, continuous time valid
            rate: self.rate,
            position: self.position,
            continuous: self.position,
            ..Context::default()
        };
        let mut data = Data {
            mode: REALTIME,
            format: SAMPLE32,
            frames: n as i32,
            num_inputs: i32::from(!self.instrument),
            num_outputs: 1,
            inputs: if self.instrument {
                null_mut()
            } else {
                &mut input
            },
            outputs: &mut output,
            input_parameters: std::ptr::from_mut(&mut self.input_params).cast(),
            output_parameters: std::ptr::from_mut(&mut self.output_params).cast(),
            input_events: if self.instance.midi {
                std::ptr::from_mut(&mut self.events).cast()
            } else {
                null_mut()
            },
            output_events: null_mut(),
            context: &mut context,
        };
        let p = &self.instance.processor;
        check(
            unsafe { (p.methods().process)(p.ptr, &mut data) },
            "process",
        )?;
        if output.silent & 1 != 0 {
            self.out_l[..n].fill(0.0);
        }
        if output.silent & 2 != 0 {
            self.out_r[..n].fill(0.0);
        }
        if !self.out_l[..n]
            .iter()
            .chain(&self.out_r[..n])
            .all(|s| s.is_finite())
        {
            return Err("VST3 · sortie audio non finie".into());
        }
        self.sync_values();
        left.copy_from_slice(&self.out_l[..n]);
        right.copy_from_slice(&self.out_r[..n]);
        self.position = self.position.saturating_add(n as i64);
        Ok(())
    }
}
