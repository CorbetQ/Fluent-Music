//! Windows x64, one stereo audio bus in each direction, default plug-in state.
//! ABI references: https://github.com/steinbergmedia/vst3_pluginterfaces
//! base/{funknown,ipluginbase}.h and vst/{ivstcomponent,ivstaudioprocessor,
//! ivsthostapplication,ivstparameterchanges,ivstprocesscontext}.h.
//! The bridge keeps Library mapped until this effect and all its COM refs drop.

use super::{Effect, Library};
use std::ffi::c_void;
use std::mem::{size_of, transmute};
use std::ptr::{addr_of, null_mut};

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
const HOST: Id = guid(0x58E595CC_DB2D4969_8B6AAF8C_36A664E5);
const PARAMETERS: Id = guid(0xA4779663_0BB64A56_B44384A8_466FEB9D);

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
    controller_id: usize,
    io_mode: usize,
    bus_count: unsafe extern "system" fn(Ptr, i32, i32) -> i32,
    bus_info: unsafe extern "system" fn(Ptr, i32, i32, i32, *mut BusInfo) -> i32,
    routing_info: usize,
    activate_bus: unsafe extern "system" fn(Ptr, i32, i32, i32, u8) -> i32,
    set_active: Enable,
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

#[repr(C)]
struct ParameterChanges {
    base: Unknown,
    count: unsafe extern "system" fn(Ptr) -> i32,
    get: unsafe extern "system" fn(Ptr, i32) -> Ptr,
    add: unsafe extern "system" fn(Ptr, *const u32, *mut i32) -> Ptr,
}

// Both callbacks are immutable, process-lifetime singleton COM objects. Each
// object's first and only field is the pointer to its vtable.
static APPLICATION: &HostApplication = &HostApplication {
    base: STATIC_BASE,
    name: host_name,
    create: unsupported,
};
static EMPTY: &ParameterChanges = &ParameterChanges {
    base: STATIC_BASE,
    count: empty_count,
    get: empty_get,
    add: empty_add,
};
const STATIC_BASE: Unknown = Unknown {
    query,
    add_ref: keep,
    release: keep,
};

unsafe extern "system" fn keep(_: Ptr) -> u32 {
    1
}
unsafe extern "system" fn query(this: Ptr, id: *const Id, out: *mut Ptr) -> i32 {
    if out.is_null() {
        return NO_INTERFACE;
    }
    *out = null_mut();
    let own = if this == addr_of!(APPLICATION) as Ptr {
        HOST
    } else {
        PARAMETERS
    };
    if id.is_null() || (*id != UNKNOWN && *id != own) {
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
unsafe extern "system" fn empty_count(_: Ptr) -> i32 {
    0
}
unsafe extern "system" fn empty_get(_: Ptr, _: i32) -> Ptr {
    null_mut()
}
unsafe extern "system" fn empty_add(_: Ptr, _: *const u32, _: *mut i32) -> Ptr {
    null_mut()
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
    processor: Interface<Processor>,
    component: Initialized,
    enabled_buses: i32,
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
            for dir in (0..self.enabled_buses).rev() {
                (c.methods().activate_bus)(c.ptr, AUDIO, dir, 0, 0);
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
            processor: Interface::owned(raw)?,
            component,
            enabled_buses: 0,
            active: false,
            processing: false,
        };
        let c = &instance.component.0;
        let p = &instance.processor;
        let bus_count = |dir| (c.methods().bus_count)(c.ptr, AUDIO, dir);
        if bus_count(INPUT) != 1 || bus_count(OUTPUT) != 1 {
            return Err("VST3 · un seul bus audio d’entrée et de sortie requis".into());
        }
        check(
            (p.methods().supports)(p.ptr, SAMPLE32),
            "audio flottant 32 bits",
        )?;
        let (mut input, mut output) = (STEREO, STEREO);
        // A plug-in may return kResultFalse while retaining its current
        // layout. Always verify its actual bus configuration afterwards.
        let status = (p.methods().arrange)(p.ptr, &mut input, 1, &mut output, 1);
        if status != 1 {
            check(status, "setBusArrangements")?;
        }
        for dir in [INPUT, OUTPUT] {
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
        for dir in [INPUT, OUTPUT] {
            check(
                (c.methods().activate_bus)(c.ptr, AUDIO, dir, 0, 1),
                "activateBus",
            )?;
            instance.enabled_buses += 1;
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
}

fn text(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len())]
}

pub fn load(lib: &Library, rate: u32, max_frames: usize) -> Result<Box<dyn Effect>, String> {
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
        let mut failure = "VST3 · aucun effet audio compatible".to_string();
        for index in 0..count {
            let mut info: ClassInfo = std::mem::zeroed();
            if (factory.methods().info)(factory.ptr, index, &mut info) != 0
                || text(&info.category) != b"Audio Module Class"
            {
                continue;
            }
            let name = String::from_utf8_lossy(text(&info.name)).into_owned();
            match Instance::start(&factory, &info.id, rate, max_frames) {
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
                    }))
                }
                Err(error) => failure = format!("{name} · {error}"),
            }
        }
        Err(failure)
    }
}

impl Effect for Vst3 {
    fn name(&self) -> &str {
        &self.name
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> Result<(), String> {
        let n = left.len();
        if n != right.len() || n > self.out_l.len() {
            return Err("VST3 · taille de bloc incorrecte".into());
        }
        if n == 0 {
            return Ok(());
        }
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
            num_inputs: 1,
            num_outputs: 1,
            inputs: &mut input,
            outputs: &mut output,
            input_parameters: addr_of!(EMPTY) as Ptr,
            output_parameters: null_mut(),
            input_events: null_mut(),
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
        left.copy_from_slice(&self.out_l[..n]);
        right.copy_from_slice(&self.out_r[..n]);
        self.position = self.position.saturating_add(n as i64);
        Ok(())
    }
}
