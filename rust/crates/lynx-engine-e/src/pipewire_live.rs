//! The live libpipewire body behind [`crate::pipewire::LivePipeWire`]: a thread loop, a context, a
//! core sync, the registry listener (`pw_registry_events`) and "LYNX" streams (`pw_stream_events`),
//! all resolved by name from `libpipewire-0.3.so.0` at run time (no link-time dependency).
//!
//! Every FFI struct below is the C ABI's layout (PipeWire 0.3/1.x `pipewire/stream.h`,
//! `pipewire/core.h`, `spa/hook.h`, `spa/buffer.h`, `spa/data.h`, `spa/utils/dict.h`); the event
//! structs carry version + the callbacks used here and zeroed room for the ones after them, so a
//! newer library's extra fields read as absent. All calls are the documented unsafe surface: each
//! pointer is checked non-null before use, objects are destroyed exactly once in reverse order,
//! and the stream's process callback holds the only other reference to its user data.
//!
//! The default-device metadata (WirePlumber's `default.configured.*`) is not bound: a synced
//! [`crate::pipewire::Registry`] carries every node and port, and a "Default" stream autoconnects
//! so the session manager moves it itself.

#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::pipewire::{MediaClass, Node, Registry, RegistryEvent, Selection, StreamProcess};
use crate::pw_channels::Port as PwPort;

// --- C ABI layouts -------------------------------------------------------------------------------------

#[repr(C)]
struct SpaList {
    next: *mut SpaList,
    prev: *mut SpaList,
}

/// `struct spa_hook` (spa/hook.h).
#[repr(C)]
struct SpaHook {
    list: SpaList,
    priv_: *mut c_void,
    destroy: Option<unsafe extern "C" fn(*mut SpaHook)>,
}

impl SpaHook {
    fn zeroed() -> Self {
        Self { list: SpaList { next: ptr::null_mut(), prev: ptr::null_mut() }, priv_: ptr::null_mut(), destroy: None }
    }
}

#[repr(C)]
struct SpaDictItem {
    key: *const c_char,
    value: *const c_char,
}

/// `struct spa_dict` (spa/utils/dict.h).
#[repr(C)]
struct SpaDict {
    n_items: u32,
    items: *const SpaDictItem,
}

/// `struct spa_data` (spa/data.h), first fields.
#[repr(C)]
struct SpaData {
    ty: u32,
    flags: u32,
    id: u64,
    data: *mut c_void,
    maxsize: u32,
    mapoffset: u32,
    size: u32,
}

/// `struct spa_buffer` (spa/buffer.h), first fields.
#[repr(C)]
struct SpaBuffer {
    n_datas: u32,
    flags: u32,
    datas: *mut SpaData,
}

/// `struct pw_registry_events`: version, global, global_remove (the rest zeroed by us).
#[repr(C)]
struct PwRegistryEvents {
    version: u32,
    global: Option<unsafe extern "C" fn(*mut c_void, u32, u32, *const c_char, u32, *const SpaDict)>,
    global_remove: Option<unsafe extern "C" fn(*mut c_void, u32)>,
}

/// `struct pw_core_events`: version, info, done, error.
#[repr(C)]
struct PwCoreEvents {
    version: u32,
    info: Option<unsafe extern "C" fn(*mut c_void, *const c_void)>,
    done: Option<unsafe extern "C" fn(*mut c_void, u32, u32)>,
    error: Option<unsafe extern "C" fn(*mut c_void, u32, u32, i32, *const c_char)>,
}

/// `struct pw_stream_events`: version, process, then the state/io/param callbacks we do not use.
#[repr(C)]
struct PwStreamEvents {
    version: u32,
    process: Option<unsafe extern "C" fn(*mut c_void)>,
    rest: [*const c_void; 16],
}

const PW_VERSION_REGISTRY_EVENTS: u32 = 1;
const PW_VERSION_CORE_EVENTS: u32 = 1;
const PW_VERSION_STREAM_EVENTS: u32 = 1;
const PW_ID_ANY: u32 = u32::MAX;
const PW_DIRECTION_INPUT: c_int = 0;
const PW_DIRECTION_OUTPUT: c_int = 1;
const PW_STREAM_FLAG_AUTOCONNECT: u32 = 1 << 1;

type PwInit = unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char);
type PwDeinit = unsafe extern "C" fn();
type PwThreadLoopNew = unsafe extern "C" fn(*const c_char, *const c_void) -> *mut c_void;
type PwThreadLoopGetLoop = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type PwThreadLoopStart = unsafe extern "C" fn(*mut c_void) -> c_int;
type PwThreadLoopStop = unsafe extern "C" fn(*mut c_void);
type PwThreadLoopDestroy = unsafe extern "C" fn(*mut c_void);
type PwContextNew = unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void;
type PwContextConnect = unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void;
type PwContextDestroy = unsafe extern "C" fn(*mut c_void);
type PwCoreDisconnect = unsafe extern "C" fn(*mut c_void) -> c_int;
type PwCoreGetRegistry =
    unsafe extern "C" fn(*mut c_void, u32, usize) -> *mut c_void;
type PwCoreSync = unsafe extern "C" fn(*mut c_void, u32, u32) -> u32;
type PwCoreAddListener = unsafe extern "C" fn(*mut c_void, *mut SpaHook, *const c_void, *mut c_void) -> c_int;
type PwRegistryAddListener = unsafe extern "C" fn(*mut c_void, *mut SpaHook, *const c_void, *mut c_void) -> c_int;
type PwProxyDestroy = unsafe extern "C" fn(*mut c_void);
type PwPropertiesNew = unsafe extern "C" fn(*const c_char, ...) -> *mut c_void;
type PwStreamNew = unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void;
type PwStreamAddListener = unsafe extern "C" fn(*mut c_void, *mut SpaHook, *const c_void, *mut c_void) -> c_int;
type PwStreamConnect = unsafe extern "C" fn(*mut c_void, c_int, u32, u32, *const c_void, usize) -> c_int;
type PwStreamDisconnect = unsafe extern "C" fn(*mut c_void) -> c_int;
type PwStreamDestroy = unsafe extern "C" fn(*mut c_void);
type PwStreamSetActive = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type PwStreamDequeueBuffer = unsafe extern "C" fn(*mut c_void) -> *mut SpaBuffer;
type PwStreamQueueBuffer = unsafe extern "C" fn(*mut c_void, *mut SpaBuffer) -> c_int;

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}
const RTLD_NOW: c_int = 2;

struct Api {
    deinit: PwDeinit,
    thread_loop_new: PwThreadLoopNew,
    thread_loop_get_loop: PwThreadLoopGetLoop,
    thread_loop_start: PwThreadLoopStart,
    thread_loop_stop: PwThreadLoopStop,
    thread_loop_destroy: PwThreadLoopDestroy,
    context_new: PwContextNew,
    context_connect: PwContextConnect,
    context_destroy: PwContextDestroy,
    core_disconnect: PwCoreDisconnect,
    core_get_registry: PwCoreGetRegistry,
    core_sync: PwCoreSync,
    core_add_listener: PwCoreAddListener,
    registry_add_listener: PwRegistryAddListener,
    proxy_destroy: PwProxyDestroy,
    properties_new: PwPropertiesNew,
    stream_new: PwStreamNew,
    stream_add_listener: PwStreamAddListener,
    stream_connect: PwStreamConnect,
    stream_disconnect: PwStreamDisconnect,
    stream_destroy: PwStreamDestroy,
    stream_set_active: PwStreamSetActive,
    stream_dequeue_buffer: PwStreamDequeueBuffer,
    stream_queue_buffer: PwStreamQueueBuffer,
}

/// SAFETY: resolved pointers are the C functions the headers declare for those names; a missing
/// symbol fails the whole connect rather than being called.
unsafe fn resolve<T>(handle: *mut c_void, name: &CStr) -> Result<T, String> {
    // SAFETY: dlsym on the live handle; checked before transmute to the declared signature.
    let p = unsafe { dlsym(handle, name.as_ptr()) };
    if p.is_null() {
        return Err(format!("libpipewire is missing {name:?}"));
    }
    Ok(unsafe { std::mem::transmute_copy(&p) })
}

/// The pump PipeWire's registry/core callbacks write into (on the thread loop's thread).
struct Pump {
    registry: std::sync::Mutex<Registry>,
    nodes: std::sync::Mutex<HashMap<u32, u32>>, // registry id -> node object id
    synced: AtomicBool,
    seq: u32,
}

fn dict_get<'a>(props: *const SpaDict, key: &str) -> Option<String> {
    if props.is_null() {
        return None;
    }
    // SAFETY: the dict and its items are PipeWire-owned and live for the callback.
    unsafe {
        let dict = &*props;
        if dict.items.is_null() {
            return None;
        }
        for i in 0..dict.n_items as usize {
            let item = &*dict.items.add(i);
            if item.key.is_null() || item.value.is_null() {
                continue;
            }
            if CStr::from_ptr(item.key).to_bytes() == key.as_bytes() {
                return Some(CStr::from_ptr(item.value).to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn num(s: &Option<String>) -> Option<u32> {
    s.as_deref().and_then(|v| v.parse().ok())
}

unsafe extern "C" fn on_global(
    data: *mut c_void,
    id: u32,
    _permissions: u32,
    ty: *const c_char,
    _version: u32,
    props: *const SpaDict,
) {
    if data.is_null() || ty.is_null() {
        return;
    }
    let pump = unsafe { &*(data as *const Pump) };
    let ty = unsafe { CStr::from_ptr(ty) }.to_string_lossy();
    let object = num(&dict_get(props, "object.id")).unwrap_or(id);
    match ty.as_ref() {
        "PipeWire:Interface:Node" => {
            let class = dict_get(props, "media.class").unwrap_or_default();
            let media = if class == "Audio/Sink" {
                MediaClass::Sink
            } else if class == "Audio/Source" {
                MediaClass::Source
            } else {
                MediaClass::Other
            };
            let node = Node::new(
                object,
                dict_get(props, "node.name").unwrap_or_default(),
                dict_get(props, "node.description").unwrap_or_default(),
                media,
            );
            pump.nodes.lock().unwrap().insert(id, object);
            pump.registry.lock().unwrap().apply(RegistryEvent::NodeAdded(node));
        }
        "PipeWire:Interface:Port" => {
            let node_id = num(&dict_get(props, "node.id")).unwrap_or(0);
            let port = PwPort {
                index: num(&dict_get(props, "port.id")).map(|v| v as i32).unwrap_or(-1),
                id: object,
                channel: dict_get(props, "audio.channel")
                    .or_else(|| dict_get(props, "port.name"))
                    .unwrap_or_default(),
            };
            pump.registry.lock().unwrap().apply(RegistryEvent::PortAdded { node: node_id, port });
        }
        _ => {}
    }
}

unsafe extern "C" fn on_global_remove(data: *mut c_void, id: u32) {
    if data.is_null() {
        return;
    }
    let pump = unsafe { &*(data as *const Pump) };
    if let Some(object) = pump.nodes.lock().unwrap().remove(&id) {
        pump.registry.lock().unwrap().apply(RegistryEvent::NodeRemoved(object));
    }
}

unsafe extern "C" fn on_core_done(data: *mut c_void, _id: u32, seq: u32) {
    if data.is_null() {
        return;
    }
    let pump = unsafe { &*(data as *const Pump) };
    if seq == pump.seq {
        pump.synced.store(true, Ordering::Release);
    }
}

/// One stream's user data, owned by the stream (its RT callback reaches it through the userdata).
pub struct StreamInner {
    api: Arc<Api>,
    stream: *mut c_void,
    hook: Box<SpaHook>,
    events: Box<PwStreamEvents>,
    // The user's callback, boxed separately so the stream can be destroyed before it drops.
    callback: Box<Box<dyn StreamProcess>>,
    frames: Arc<AtomicU64>,
    channels: usize,
    input: bool,
    connected: bool,
}

// SAFETY: the stream and its callback are only touched through the process callback (PipeWire's
// data thread) and `disconnect_and_destroy`, which runs after disconnect stops that thread's calls.
unsafe impl Send for StreamInner {}

impl StreamInner {
    pub fn set_active(&self, active: bool) {
        if !self.stream.is_null() {
            // SAFETY: a live stream of this connection (see the struct note).
            unsafe {
                (self.api.stream_set_active)(self.stream, active as c_int);
            }
        }
    }

    pub fn disconnect_and_destroy(mut self) {
        self.disconnect_and_destroy_inner();
    }

    fn disconnect_and_destroy_inner(&mut self) {
        if self.connected && !self.stream.is_null() {
            // SAFETY: disconnect joins the data thread's use of this stream, then destroy frees it.
            unsafe {
                (self.api.stream_disconnect)(self.stream);
                (self.api.stream_destroy)(self.stream);
            }
            self.connected = false;
            self.stream = ptr::null_mut();
        }
    }
}

impl Drop for StreamInner {
    fn drop(&mut self) {
        self.disconnect_and_destroy_inner();
    }
}

unsafe extern "C" fn on_stream_process(data: *mut c_void) {
    if data.is_null() {
        return;
    }
    // SAFETY: userdata is the StreamInner that owns this call; PipeWire calls it only while the
    // stream is connected, and disconnect (in disconnect_and_destroy_inner) precedes the drop.
    let inner = unsafe { &mut *(data as *mut StreamInner) };
    if inner.stream.is_null() {
        return;
    }
    // SAFETY: dequeue on the connected stream; the buffer is queued back below before returning.
    let buffer = unsafe { (inner.api.stream_dequeue_buffer)(inner.stream) };
    if buffer.is_null() {
        return;
    }
    // SAFETY: buffer/datas are PipeWire-owned for this call; we touch only datas[0]'s float range
    // (bounded by its size) and hand the buffer straight back.
    unsafe {
        let buffer_ref = &mut *buffer;
        if buffer_ref.n_datas > 0 && !buffer_ref.datas.is_null() {
            let data0 = &mut *buffer_ref.datas;
            if !data0.data.is_null() && data0.size >= 4 {
                let floats = (data0.size / 4) as usize;
                let channels = inner.channels.max(1);
                let frames = floats / channels;
                let slice = std::slice::from_raw_parts_mut(data0.data as *mut f32, frames * channels);
                if inner.input {
                    let mut owned = slice.to_vec();
                    inner.callback.process(&mut owned, frames, channels);
                    slice.copy_from_slice(&owned);
                } else {
                    inner.callback.process(slice, frames, channels);
                }
                inner.frames.fetch_add(frames as u64, Ordering::Relaxed);
            }
        }
        (inner.api.stream_queue_buffer)(inner.stream, buffer);
    }
}

pub struct ConnectionInner {
    api: Arc<Api>,
    handle: *mut c_void,
    thread_loop: *mut c_void,
    context: *mut c_void,
    core: *mut c_void,
    pump: Box<Pump>,
    core_hook: Box<SpaHook>,
    core_events: Box<PwCoreEvents>,
    registry_hook: Box<SpaHook>,
    registry_events: Box<PwRegistryEvents>,
    registry_proxy: *mut c_void,
    seq: u32,
}

// SAFETY: the connection is driven from one thread at a time by its owner; PipeWire's own thread
// touches only the pump (behind locks) and live streams, which outlive it via disconnect on drop.
unsafe impl Send for ConnectionInner {}

impl ConnectionInner {
    pub fn connect() -> Result<Self, String> {
        // SAFETY: dlopen with a NUL-terminated name; checked, closed in Drop after every object.
        let handle = unsafe { dlopen(c"libpipewire-0.3.so.0".as_ptr(), RTLD_NOW) };
        if handle.is_null() {
            return Err("libpipewire-0.3.so.0 not found".into());
        }
        let built = Self::connect_loaded(handle);
        if let Err(e) = &built {
            // SAFETY: the handle is the one dlopen returned.
            unsafe {
                dlclose(handle);
            }
            let _ = e;
        }
        built
    }

    fn connect_loaded(handle: *mut c_void) -> Result<Self, String> {
        // SAFETY: each symbol is resolved and checked before use (resolve); pw_init runs first.
        unsafe {
            let init: PwInit = resolve(handle, c"pw_init")?;
            init(ptr::null_mut(), ptr::null_mut());
        }
        let api = Arc::new(Api {
            // SAFETY: see resolve.
            deinit: unsafe { resolve(handle, c"pw_deinit")? },
            thread_loop_new: unsafe { resolve(handle, c"pw_thread_loop_new")? },
            thread_loop_get_loop: unsafe { resolve(handle, c"pw_thread_loop_get_loop")? },
            thread_loop_start: unsafe { resolve(handle, c"pw_thread_loop_start")? },
            thread_loop_stop: unsafe { resolve(handle, c"pw_thread_loop_stop")? },
            thread_loop_destroy: unsafe { resolve(handle, c"pw_thread_loop_destroy")? },
            context_new: unsafe { resolve(handle, c"pw_context_new")? },
            context_connect: unsafe { resolve(handle, c"pw_context_connect")? },
            context_destroy: unsafe { resolve(handle, c"pw_context_destroy")? },
            core_disconnect: unsafe { resolve(handle, c"pw_core_disconnect")? },
            core_get_registry: unsafe { resolve(handle, c"pw_core_get_registry")? },
            core_sync: unsafe { resolve(handle, c"pw_core_sync")? },
            core_add_listener: unsafe { resolve(handle, c"pw_core_add_listener")? },
            registry_add_listener: unsafe { resolve(handle, c"pw_registry_add_listener")? },
            proxy_destroy: unsafe { resolve(handle, c"pw_proxy_destroy")? },
            properties_new: unsafe { resolve(handle, c"pw_properties_new")? },
            stream_new: unsafe { resolve(handle, c"pw_stream_new")? },
            stream_add_listener: unsafe { resolve(handle, c"pw_stream_add_listener")? },
            stream_connect: unsafe { resolve(handle, c"pw_stream_connect")? },
            stream_disconnect: unsafe { resolve(handle, c"pw_stream_disconnect")? },
            stream_destroy: unsafe { resolve(handle, c"pw_stream_destroy")? },
            stream_set_active: unsafe { resolve(handle, c"pw_stream_set_active")? },
            stream_dequeue_buffer: unsafe { resolve(handle, c"pw_stream_dequeue_buffer")? },
            stream_queue_buffer: unsafe { resolve(handle, c"pw_stream_queue_buffer")? },
        });
        let fail = |api: &Arc<Api>, it: *mut c_void, ctx: *mut c_void, msg: &str| -> String {
            if !ctx.is_null() {
                unsafe { (api.context_destroy)(ctx) };
            }
            if !it.is_null() {
                unsafe { (api.thread_loop_destroy)(it) };
            }
            unsafe { (api.deinit)() };
            msg.to_string()
        };
        // SAFETY: the documented sequence (thread loop, its loop, context, connect, start); each
        // non-null object is destroyed exactly once, here on failure and in Drop on success.
        unsafe {
            let thread_loop = (api.thread_loop_new)(c"lynx".as_ptr(), ptr::null());
            if thread_loop.is_null() {
                return Err(fail(&api, thread_loop, ptr::null_mut(), "pw_thread_loop_new failed"));
            }
            let context = (api.context_new)((api.thread_loop_get_loop)(thread_loop), ptr::null_mut(), 0);
            if context.is_null() {
                return Err(fail(&api, thread_loop, context, "pw_context_new failed"));
            }
            let core = (api.context_connect)(context, ptr::null_mut(), 0);
            if core.is_null() {
                return Err(fail(&api, thread_loop, context, "pw_context_connect failed: no daemon answers"));
            }
            if (api.thread_loop_start)(thread_loop) != 0 {
                (api.core_disconnect)(core);
                return Err(fail(&api, thread_loop, context, "pw_thread_loop_start failed"));
            }
            let mut pump = Box::new(Pump {
                registry: std::sync::Mutex::new(Registry::default()),
                nodes: std::sync::Mutex::new(HashMap::new()),
                synced: AtomicBool::new(false),
                seq: 0,
            });
            let mut core_events = Box::new(PwCoreEvents { version: PW_VERSION_CORE_EVENTS, info: None, done: Some(on_core_done), error: None });
            let mut core_hook = Box::new(SpaHook::zeroed());
            if (api.core_add_listener)(core, &mut *core_hook, &mut *core_events as *mut PwCoreEvents as *const c_void, &*pump as *const Pump as *mut c_void) != 0 {
                (api.core_disconnect)(core);
                (api.thread_loop_stop)(thread_loop);
                return Err(fail(&api, thread_loop, context, "pw_core_add_listener failed"));
            }
            let seq = (api.core_sync)(core, PW_ID_ANY, 0);
            pump.seq = seq;
            let registry_proxy = (api.core_get_registry)(core, PW_VERSION_REGISTRY_EVENTS, 0);
            if registry_proxy.is_null() {
                (api.core_disconnect)(core);
                (api.thread_loop_stop)(thread_loop);
                return Err(fail(&api, thread_loop, context, "pw_core_get_registry failed"));
            }
            let mut registry_events = Box::new(PwRegistryEvents { version: PW_VERSION_REGISTRY_EVENTS, global: Some(on_global), global_remove: Some(on_global_remove) });
            let mut registry_hook = Box::new(SpaHook::zeroed());
            if (api.registry_add_listener)(registry_proxy, &mut *registry_hook, &mut *registry_events as *mut PwRegistryEvents as *const c_void, &*pump as *const Pump as *mut c_void) != 0 {
                (api.proxy_destroy)(registry_proxy);
                (api.core_disconnect)(core);
                (api.thread_loop_stop)(thread_loop);
                return Err(fail(&api, thread_loop, context, "pw_registry_add_listener failed"));
            }
            let _ = &mut core_events;
            let _ = &mut registry_events;
            Ok(Self {
                api,
                handle,
                thread_loop,
                context,
                core,
                pump,
                core_hook,
                core_events,
                registry_hook,
                registry_events,
                registry_proxy,
                seq,
            })
        }
    }

    /// `pw_core_sync` round-trip: waits for the initial registry enumeration (or the timeout).
    pub fn sync_registry(&mut self, timeout_ms: u64) -> Registry {
        self.pump.synced.store(false, Ordering::Release);
        // SAFETY: a live core of this connection.
        unsafe {
            self.seq = (self.api.core_sync)(self.core, PW_ID_ANY, 0);
        }
        self.pump.seq = self.seq;
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms.max(1));
        while !self.pump.synced.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        std::mem::take(&mut *self.pump.registry.lock().unwrap())
    }

    pub fn create_stream(
        &mut self,
        input: bool,
        channels: usize,
        target: &Selection,
        registry: &Registry,
        callback: Box<dyn StreamProcess>,
    ) -> Result<(Box<StreamInner>, Arc<AtomicU64>), String> {
        let channels = channels.max(1);
        let target_id = match target {
            Selection::Default => PW_ID_ANY,
            Selection::Named(_) => target.resolve(registry, input).map(|n| n.id).unwrap_or(PW_ID_ANY),
        };
        let media = if input { c"Stream/Input/Audio" } else { c"Stream/Output/Audio" };
        // SAFETY: pw_properties_new takes key/value C-string pairs terminated by NULL (variadic);
        // the properties are consumed by pw_stream_new.
        let props = unsafe {
            (self.api.properties_new)(
                c"media.class".as_ptr(),
                media.as_ptr(),
                c"node.name".as_ptr(),
                c"LYNX".as_ptr(),
                c"node.description".as_ptr(),
                c"LYNX".as_ptr(),
                ptr::null::<c_char>(),
            )
        };
        if props.is_null() {
            return Err("pw_properties_new failed".into());
        }
        // SAFETY: a live core; the stream is disconnected and destroyed by StreamInner's Drop.
        let stream = unsafe { (self.api.stream_new)(self.core, c"LYNX".as_ptr(), props) };
        if stream.is_null() {
            return Err("pw_stream_new failed".into());
        }
        let frames = Arc::new(AtomicU64::new(0));
        let mut inner = Box::new(StreamInner {
            api: self.api.clone(),
            stream,
            hook: Box::new(SpaHook::zeroed()),
            events: Box::new(PwStreamEvents { version: PW_VERSION_STREAM_EVENTS, process: Some(on_stream_process), rest: [ptr::null(); 16] }),
            callback: Box::new(callback),
            frames: frames.clone(),
            channels,
            input,
            connected: false,
        });
        let userdata = &mut *inner as *mut StreamInner as *mut c_void;
        // SAFETY: the events/hook/userdata outlive the connection of the stream (inner owns them
        // until disconnect); PipeWire calls process only while connected.
        unsafe {
            if (inner.api.stream_add_listener)(stream, &mut *inner.hook, &mut *inner.events as *mut PwStreamEvents as *const c_void, userdata) != 0 {
                return Err("pw_stream_add_listener failed".into());
            }
            let dir = if input { PW_DIRECTION_INPUT } else { PW_DIRECTION_OUTPUT };
            if (inner.api.stream_connect)(stream, dir, target_id, PW_STREAM_FLAG_AUTOCONNECT, ptr::null(), 0) != 0 {
                return Err("pw_stream_connect failed".into());
            }
        }
        inner.connected = true;
        Ok((inner, frames))
    }
}

impl Drop for ConnectionInner {
    fn drop(&mut self) {
        // SAFETY: reverse of connect: proxy, core, context, stopped thread loop, deinit, dlclose.
        unsafe {
            if !self.registry_proxy.is_null() {
                (self.api.proxy_destroy)(self.registry_proxy);
                self.registry_proxy = ptr::null_mut();
            }
            if !self.core.is_null() {
                (self.api.core_disconnect)(self.core);
                self.core = ptr::null_mut();
            }
            if !self.context.is_null() {
                (self.api.context_destroy)(self.context);
                self.context = ptr::null_mut();
            }
            if !self.thread_loop.is_null() {
                (self.api.thread_loop_stop)(self.thread_loop);
                (self.api.thread_loop_destroy)(self.thread_loop);
                self.thread_loop = ptr::null_mut();
            }
            (self.api.deinit)();
            dlclose(self.handle);
        }
    }
}
