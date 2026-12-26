//! Standalone CLAP fixture. Build as a cdylib; needs only std.
//! One stereo effect, fixed gain 0.5, deliberately no in-place support.

use std::ffi::{c_char, c_void, CStr};
use std::ptr::null;

type Text = *const c_char;
type Handle = *const Plugin;
const VERSION: [u32; 3] = [1, 2, 11];
const ID: &CStr = c"local.fluent.fixture.half";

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
    create: unsafe extern "C" fn(*const Factory, *const c_void, Text) -> Handle,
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
    reset: extern "C" fn(Handle),
    process: unsafe extern "C" fn(Handle, *const Process) -> i32,
    extension: unsafe extern "C" fn(Handle, Text) -> *const c_void,
    callback: extern "C" fn(Handle),
}

#[derive(Default)]
struct State {
    initialized: bool,
    processing: bool,
    min: u32,
    max: u32,
}

#[repr(C)]
struct AudioPorts {
    count: extern "C" fn(Handle, bool) -> u32,
    get: unsafe extern "C" fn(Handle, u32, bool, *mut Port) -> bool,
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
    in_events: *const c_void,
    out_events: *const c_void,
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
    1
}
extern "C" fn descriptor(_: *const Factory, index: u32) -> *const Descriptor {
    if index == 0 {
        &DESC
    } else {
        null()
    }
}
unsafe extern "C" fn create(_: *const Factory, host: *const c_void, id: Text) -> Handle {
    if host.is_null() || id.is_null() || CStr::from_ptr(id) != ID {
        return null();
    }
    Box::into_raw(Box::new(Plugin {
        descriptor: &DESC,
        data: Box::into_raw(Box::<State>::default()),
        init,
        destroy,
        activate,
        deactivate,
        start,
        stop,
        reset: noop,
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
extern "C" fn port_count(_: Handle, _: bool) -> u32 {
    1
}
unsafe extern "C" fn port(_: Handle, index: u32, input: bool, out: *mut Port) -> bool {
    if index != 0 || out.is_null() {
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
unsafe extern "C" fn extension(_: Handle, id: Text) -> *const c_void {
    if !id.is_null() && CStr::from_ptr(id) == c"clap.audio-ports" {
        std::ptr::from_ref(&PORTS).cast()
    } else {
        null()
    }
}
unsafe extern "C" fn process(p: Handle, data: *const Process) -> i32 {
    let s = &*(*p).data;
    let Some(block) = data.as_ref() else {
        return 0;
    };
    if !s.processing
        || !(s.min..=s.max).contains(&block.frames)
        || block.inputs != 1
        || block.outputs != 1
        || block.in_events.is_null()
        || block.out_events.is_null()
    {
        return 0;
    }
    let Some(src) = block.input.as_ref() else {
        return 0;
    };
    let Some(dst) = block.output.as_mut() else {
        return 0;
    };
    if src.channels != 2
        || dst.channels != 2
        || src.data.is_null()
        || dst.data.is_null()
        || !src.data64.is_null()
        || !dst.data64.is_null()
    {
        return 0;
    }
    dst.constant = src.constant;
    for ch in 0..2 {
        let a = *src.data.add(ch);
        let b = *dst.data.add(ch);
        if a.is_null() || b.is_null() || a == b {
            return 0;
        }
        for i in 0..block.frames as usize {
            *b.add(i) = *a.add(i) * 0.5;
        }
    }
    1
}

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
