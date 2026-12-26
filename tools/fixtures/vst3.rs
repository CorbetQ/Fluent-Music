//! Standalone Windows x64 test DLL. One instance, one fixed stereo gain.
//! Build with rustc --edition 2021 --crate-type cdylib vst3.rs -o gain.vst3.
//! Independent, deliberately strict probe for the bridge's VST 3 interface.

use std::ffi::c_void;
use std::ptr::{addr_of, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::SeqCst};

type Ptr = *mut c_void;
type Id = [u8; 16];
const CLASS: Id = *b"FluentGainProbe1";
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
    } else {
        *out = match *id {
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
    1
}
#[repr(C)]
struct ClassInfo {
    id: Id,
    instances: i32,
    category: [u8; 32],
    name: [u8; 64],
}
unsafe extern "system" fn class_info(_: Ptr, index: i32, out: *mut ClassInfo) -> i32 {
    if index != 0 || out.is_null() {
        return 1;
    }
    let mut info = ClassInfo {
        id: CLASS,
        instances: 1,
        category: [0; 32],
        name: [0; 64],
    };
    info.category[..18].copy_from_slice(b"Audio Module Class");
    let name = b"Fluent Test Gain 0.5";
    info.name[..name.len()].copy_from_slice(name);
    out.write(info);
    0
}
unsafe extern "system" fn create(_: Ptr, class: *const Id, id: *const Id, out: *mut Ptr) -> i32 {
    if out.is_null() {
        return 1;
    }
    *out = null_mut();
    if class.is_null() || *class != CLASS || INSTANCE_REFS.load(SeqCst) != 0 {
        return 1;
    }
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
    i32::from(media == 0 && matches!(dir, 0 | 1) && INITIALIZED.load(SeqCst))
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
        channels: 2,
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
        ins != 1 || outs != 1 || input.is_null() || output.is_null() || *input != 3 || *output != 3,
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
unsafe extern "system" fn process(this: Ptr, block: *mut Data) -> i32 {
    let Some(data) = block.as_ref() else { return 1 };
    if this != addr_of!(PROCESSOR) as Ptr
        || !RUNNING.load(SeqCst)
        || data.mode != 0
        || data.format != 0
        || data.ins != 1
        || data.outs != 1
        || data.frames <= 0
        || data.frames > LIMIT.load(SeqCst)
        || data.params_in.is_null()
    {
        return 1;
    }
    let Some(time) = data.time.as_ref() else {
        return 1;
    };
    if time.rate.to_bits() != RATE.load(SeqCst) || time.position as u64 != POSITION.load(SeqCst) {
        return 1;
    }
    let (Some(input), Some(output)) = (data.input.as_ref(), data.output.as_ref()) else {
        return 1;
    };
    if input.count != 2
        || output.count != 2
        || input.channels.is_null()
        || output.channels.is_null()
    {
        return 1;
    }
    for ch in 0..2 {
        let src = *input.channels.add(ch);
        let dst = *output.channels.add(ch);
        if src.is_null() || dst.is_null() || src == dst {
            return 1;
        }
        for i in 0..data.frames as usize {
            *dst.add(i) = *src.add(i) * 0.5;
        }
    }
    POSITION.fetch_add(data.frames as u64, SeqCst);
    0
}
