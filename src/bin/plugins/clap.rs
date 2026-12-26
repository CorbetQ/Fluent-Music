//! CLAP 1.x stereo effect adapter for the single-threaded bridge.
//! ABI: https://github.com/free-audio/clap/tree/main/include/clap (1.2.11)
//! The caller retains the loaded Library until the effect is dropped.

use super::{Effect, Library};
use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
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
    size: extern "C" fn(*const Self) -> u32,
    get: extern "C" fn(*const Self, u32) -> *const c_void,
}

#[repr(C)]
struct OutputEvents {
    context: *mut c_void,
    try_push: extern "C" fn(*const Self, *const c_void) -> bool,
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
    assert!(size_of::<Buffer>() == 32);
    assert!(size_of::<Process>() == 64);
};

extern "C" fn no_events(_: *const InputEvents) -> u32 {
    0
}
extern "C" fn no_event(_: *const InputEvents, _: u32) -> *const c_void {
    null()
}
extern "C" fn discard(_: *const OutputEvents, _: *const c_void) -> bool {
    false
}
extern "C" fn no_extension(_: *const Host, _: Text) -> *const c_void {
    null()
}
extern "C" fn request_process(_: *const Host) {} // Every incoming block is processed.

#[derive(Default)]
struct Requests {
    restart: AtomicBool,
    callback: AtomicBool,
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
}

impl Instance {
    unsafe fn create(factory: &Factory, id: Text) -> Result<Self, String> {
        let requests = Arc::<Requests>::default();
        let host = Rc::new(Host {
            version: [1, 2, 11],
            data: Arc::as_ptr(&requests).cast_mut().cast(),
            name: c"Fluent Music".as_ptr(),
            vendor: c"Fluent Music".as_ptr(),
            url: c"".as_ptr(),
            host_version: c"0.2.0".as_ptr(),
            extension: no_extension,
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
        for input in [true, false] {
            let mut info: PortInfo = std::mem::zeroed();
            if count(p, input) != 1 || !get(p, 0, input, &mut info) || info.channels != 2 {
                return Err("Une entrée et une sortie stéréo CLAP sont requises.".into());
            }
            if !info.port_type.is_null() {
                let kind = CStr::from_ptr(info.port_type);
                if !kind.is_empty() && kind != c"stereo" {
                    return Err("Type de port CLAP non stéréo.".into());
                }
            }
        }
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
}

impl Effect for Stereo {
    fn name(&self) -> &str {
        &self.name
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> Result<(), String> {
        let frames = left.len();
        let max = self.output[0].len();
        if frames == 0 || frames > max || right.len() != frames {
            return Err("Dimensions du bloc CLAP invalides.".into());
        }
        let instance = &mut self.instance;
        let plugin = instance.plugin;
        unsafe {
            if instance.requests.callback.swap(false, Ordering::AcqRel) {
                (*plugin).on_main_thread.unwrap()(plugin);
            }
            if instance.requests.restart.swap(false, Ordering::AcqRel) {
                instance.stop();
                instance.start(self.rate, max as u32)?;
            }
        }
        if !instance.processing {
            return Err("Traitement CLAP arrêté.".into());
        }
        let [l, r] = &mut self.output;
        l[..frames].fill(0.0);
        r[..frames].fill(0.0);
        let mut src = [left.as_mut_ptr(), right.as_mut_ptr()];
        let mut dst = [l.as_mut_ptr(), r.as_mut_ptr()];
        let input = Buffer::stereo(&mut src);
        let mut output = Buffer::stereo(&mut dst);
        let events = InputEvents {
            context: null_mut(),
            size: no_events,
            get: no_event,
        };
        let sink = OutputEvents {
            context: null_mut(),
            try_push: discard,
        };
        let block = Process {
            steady_time: self.clock,
            frames: frames as u32,
            transport: null(),
            inputs: &input,
            outputs: &mut output,
            input_count: 1,
            output_count: 1,
            in_events: &events,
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

unsafe fn find_effect(
    factory: &Factory,
    rate: u32,
    max: u32,
) -> Result<(Instance, String), String> {
    let count = factory.count.ok_or("Fabrique CLAP incomplète.")?(factory);
    let descriptor = factory.descriptor.ok_or("Descripteurs CLAP absents.")?;
    let mut error = String::from("Aucun effet audio CLAP stéréo compatible.");
    // Prefer explicitly advertised effects. Some old effects have no tags;
    // use port inspection as a fallback, but do not load instrument-only entries.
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
            if !d.features.is_null() {
                for j in 0..128 {
                    let tag = *d.features.add(j);
                    if tag.is_null() {
                        break;
                    }
                    let feature = CStr::from_ptr(tag);
                    effect |= feature == c"audio-effect";
                    instrument |= feature == c"instrument" || feature == c"note-effect";
                }
            }
            if effect != tagged || (!effect && instrument) {
                continue;
            }
            let name = CStr::from_ptr(d.name).to_string_lossy();
            if name.trim().is_empty() {
                continue;
            }
            let instance = Instance::create(factory, d.id).and_then(|mut i| {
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

pub fn load(lib: &Library, rate: u32, max_frames: usize) -> Result<Box<dyn Effect>, String> {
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
        let (instance, name) = find_effect(factory, rate, max_frames as u32)?;
        Ok(Box::new(Stereo {
            instance,
            _session: session,
            name,
            rate,
            clock: 0,
            output: [vec![0.0; max_frames], vec![0.0; max_frames]],
        }))
    }
}
