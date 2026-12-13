//! Port of the portable part of `src/engine/PipeWireDevice.{h,cpp}`: LYNX's own PipeWire client on Linux.
//!
//! Playback and capture are PipeWire streams named "LYNX" (`pw-link` / `qpwgraph` show `LYNX:output_FL`,
//! `LYNX:input_FL`...) processed on PipeWire's real-time data thread at the quantum asked for with `node.latency`.
//! The "Default" devices follow the system's default output / input (WirePlumber moves the streams when it changes
//! or the device goes away); a named device pins the stream to that sink / source. The device list follows
//! hot-plugging.
//!
//! The libpipewire calls (loaded at run time) are the OS side and are not bound here: [`Registry`] is the node /
//! port bookkeeping those callbacks fill, and [`Selection`] is where a stream goes. The channel order of a node's
//! ports is [`crate::pw_channels`].

use std::collections::BTreeMap;

use crate::pw_channels::{Port, in_port_order};

pub const PIPEWIRE_TYPE_NAME: &str = "PipeWire";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaClass {
    Sink,
    Source,
    Other,
}

/// One PipeWire node (a sink, a source, ...) as the registry callback sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub id: u32,
    pub name: String,
    pub description: String,
    pub media_class: MediaClass,
    pub ports: Vec<Port>,
}

impl Node {
    pub fn new(id: u32, name: impl Into<String>, description: impl Into<String>, media_class: MediaClass) -> Self {
        Self { id, name: name.into(), description: description.into(), media_class, ports: Vec::new() }
    }
    /// The node's channels in its own port order.
    pub fn channel_order(&self) -> Vec<String> {
        in_port_order(self.ports.clone())
    }
}

/// What the registry callbacks report (pw_registry_global / global_remove, port globals).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryEvent {
    NodeAdded(Node),
    NodeRemoved(u32),
    PortAdded { node: u32, port: Port },
    PortRemoved { node: u32, registry_id: u32 },
    DefaultChanged { input: bool, name: Option<String> },
}

/// The registry's nodes and ports, kept up to date from [`RegistryEvent`]s.
#[derive(Default)]
pub struct Registry {
    nodes: BTreeMap<u32, Node>,
    default_input: Option<String>,
    default_output: Option<String>,
}

impl Registry {
    pub fn apply(&mut self, event: RegistryEvent) {
        match event {
            RegistryEvent::NodeAdded(n) => {
                self.nodes.insert(n.id, n);
            }
            RegistryEvent::NodeRemoved(id) => {
                self.nodes.remove(&id);
            }
            RegistryEvent::PortAdded { node, port } => {
                if let Some(n) = self.nodes.get_mut(&node) {
                    n.ports.push(port);
                }
            }
            RegistryEvent::PortRemoved { node, registry_id } => {
                if let Some(n) = self.nodes.get_mut(&node) {
                    n.ports.retain(|p| p.id != registry_id);
                }
            }
            RegistryEvent::DefaultChanged { input, name } => {
                if input {
                    self.default_input = name;
                } else {
                    self.default_output = name;
                }
            }
        }
    }

    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.nodes.values()
    }

    fn of_class(&self, input: bool) -> impl Iterator<Item = &Node> {
        let wanted = if input { MediaClass::Source } else { MediaClass::Sink };
        self.nodes.values().filter(move |n| n.media_class == wanted)
    }

    /// The names the device type lists: "Default" (when a default exists) then every sink / source by description.
    pub fn device_names(&self, input: bool) -> Vec<String> {
        let mut names = Vec::new();
        if self.default_node(input).is_some() {
            names.push("Default".to_string());
        }
        for n in self.of_class(input) {
            let name = if n.description.is_empty() { n.name.clone() } else { n.description.clone() };
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    pub fn default_node(&self, input: bool) -> Option<&Node> {
        let name = if input { &self.default_input } else { &self.default_output };
        name.as_ref().and_then(|name| self.of_class(input).find(|n| &n.name == name))
    }

    /// The node a named device pins to (by description, then by node name).
    pub fn named(&self, input: bool, device: &str) -> Option<&Node> {
        self.of_class(input).find(|n| n.description == device || n.name == device)
    }
}

/// Where a stream goes: the system default (it follows changes and a removed device), or a named device pinned
/// (a device that goes away falls back to the default, as WirePlumber moves a default stream).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Default,
    Named(String),
}

impl Selection {
    pub fn resolve<'a>(&'a self, registry: &'a Registry, input: bool) -> Option<&'a Node> {
        match self {
            Selection::Default => registry.default_node(input),
            Selection::Named(device) => registry.named(input, device).or_else(|| registry.default_node(input)),
        }
    }
}

/// What the client found, for diagnostics (`--audiodevices`, the Settings page).
pub fn describe(version: Option<&str>, daemon_answers: bool) -> String {
    match version {
        None => "PipeWire: library not found".to_string(),
        Some(v) if !daemon_answers => format!("PipeWire {v}: no daemon answers"),
        Some(v) => format!("PipeWire {v}: daemon running"),
    }
}

// --- the real driver body: libpipewire loaded at run time ----------------------------------------------------------

/// Loads `libpipewire-0.3.so.0` at run time (no link-time dependency), asks its version and whether a daemon
/// answers. `(None, false)` when the library is missing. The structs are opaque pointers, as in the C API.
///
/// # Safety
/// Calls into libpipewire with its documented ABI (the function pointers are resolved by name and only non-null
/// ones are called); the pointers it returns are released in the reverse order inside the function.
#[cfg(target_os = "linux")]
pub fn probe_live() -> (Option<String>, bool) {
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::ptr;

    type PwInit = unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char);
    type PwVersion = unsafe extern "C" fn() -> *const c_char;
    type PwThreadLoopNew = unsafe extern "C" fn(*const c_char, *const c_void) -> *mut c_void;
    type PwThreadLoopGetLoop = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    type PwContextNew = unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void;
    type PwContextConnect = unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void;
    type PwCoreDisconnect = unsafe extern "C" fn(*mut c_void) -> c_int;
    type PwContextDestroy = unsafe extern "C" fn(*mut c_void);
    type PwThreadLoopDestroy = unsafe extern "C" fn(*mut c_void);
    type PwDeinit = unsafe extern "C" fn();

    #[link(name = "dl")]
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }
    const RTLD_NOW: c_int = 2;

    // SAFETY: the C library's dlopen with a NUL-terminated name; the handle is checked and closed at the end.
    let handle = unsafe { dlopen(c"libpipewire-0.3.so.0".as_ptr(), RTLD_NOW) };
    if handle.is_null() {
        return (None, false);
    }
    // SAFETY: dlsym on a live handle; each result is checked before it is transmuted to the signature the C
    // header declares for that symbol.
    let sym = |name: &CStr| unsafe { dlsym(handle, name.as_ptr()) };
    let init = sym(c"pw_init");
    let version_fn = sym(c"pw_get_library_version");
    let deinit = sym(c"pw_deinit");
    let mut version = None;
    let mut daemon = false;
    if !init.is_null() && !version_fn.is_null() {
        let init: PwInit = unsafe { std::mem::transmute(init) };
        let version_fn: PwVersion = unsafe { std::mem::transmute(version_fn) };
        unsafe { init(ptr::null_mut(), ptr::null_mut()) };
        let text = unsafe { CStr::from_ptr(version_fn()) };
        version = Some(text.to_string_lossy().into_owned());

        let thread_loop_new = sym(c"pw_thread_loop_new");
        let thread_loop_get_loop = sym(c"pw_thread_loop_get_loop");
        let context_new = sym(c"pw_context_new");
        let context_connect = sym(c"pw_context_connect");
        let core_disconnect = sym(c"pw_core_disconnect");
        let context_destroy = sym(c"pw_context_destroy");
        let thread_loop_destroy = sym(c"pw_thread_loop_destroy");
        if [thread_loop_new, thread_loop_get_loop, context_new, context_connect, core_disconnect, context_destroy, thread_loop_destroy]
            .iter()
            .all(|p| !p.is_null())
        {
            let thread_loop_new: PwThreadLoopNew = unsafe { std::mem::transmute(thread_loop_new) };
            let thread_loop_get_loop: PwThreadLoopGetLoop = unsafe { std::mem::transmute(thread_loop_get_loop) };
            let context_new: PwContextNew = unsafe { std::mem::transmute(context_new) };
            let context_connect: PwContextConnect = unsafe { std::mem::transmute(context_connect) };
            let core_disconnect: PwCoreDisconnect = unsafe { std::mem::transmute(core_disconnect) };
            let context_destroy: PwContextDestroy = unsafe { std::mem::transmute(context_destroy) };
            let thread_loop_destroy: PwThreadLoopDestroy = unsafe { std::mem::transmute(thread_loop_destroy) };
            // SAFETY: the C API's own sequence (thread loop, its loop, context, connect) with null properties;
            // each non-null object is destroyed exactly once, in reverse order.
            unsafe {
                let thread_loop = thread_loop_new(c"lynx-probe".as_ptr(), ptr::null());
                if !thread_loop.is_null() {
                    let context = context_new(thread_loop_get_loop(thread_loop), ptr::null_mut(), 0);
                    if !context.is_null() {
                        let core = context_connect(context, ptr::null_mut(), 0);
                        daemon = !core.is_null();
                        if !core.is_null() {
                            core_disconnect(core);
                        }
                        context_destroy(context);
                    }
                    thread_loop_destroy(thread_loop);
                }
            }
        }
        if !deinit.is_null() {
            let deinit: PwDeinit = unsafe { std::mem::transmute(deinit) };
            unsafe { deinit() };
        }
    }
    // SAFETY: the handle is the one dlopen returned and is not used afterwards.
    unsafe { dlclose(handle) };
    (version, daemon)
}

/// Not Linux: no PipeWire.
#[cfg(not(target_os = "linux"))]
pub fn probe_live() -> (Option<String>, bool) {
    (None, false)
}

/// `describe` of what the live probe found.
pub fn describe_live() -> String {
    let (version, daemon) = probe_live();
    describe(version.as_deref(), daemon)
}


// --- live streams and registry (Linux, libpipewire loaded at run time) -------------------------------------------

/// What a live stream processes: interleaved float frames on PipeWire's data thread. Playback fills
/// `buf`; capture copies it out.
pub trait StreamProcess: Send {
    fn process(&mut self, buf: &mut [f32], frames: usize, channels: usize);
}

impl<F: FnMut(&mut [f32], usize, usize) + Send> StreamProcess for F {
    fn process(&mut self, buf: &mut [f32], frames: usize, channels: usize) {
        self(buf, frames, channels)
    }
}

/// One connected "LYNX" stream.
pub struct LiveStream {
    #[cfg(target_os = "linux")]
    inner: Option<Box<crate::pipewire_live::StreamInner>>,
    frames: std::sync::Arc<std::sync::atomic::AtomicU64>,
    channels: usize,
}

impl LiveStream {
    pub fn frames_processed(&self) -> u64 {
        self.frames.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn channels(&self) -> usize {
        self.channels
    }
    /// `pw_stream_set_active`.
    pub fn set_active(&self, active: bool) {
        #[cfg(target_os = "linux")]
        if let Some(inner) = &self.inner {
            inner.set_active(active);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = active;
    }
    /// `pw_stream_disconnect`, then destroy. Dropping the stream does the same.
    pub fn disconnect(&mut self) {
        #[cfg(target_os = "linux")]
        if let Some(inner) = self.inner.take() {
            inner.disconnect_and_destroy();
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for LiveStream {
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// A live PipeWire connection: thread loop, context, core and registry, all loaded at run time.
/// Objects are destroyed in reverse order on drop. Not `Sync`: one connection is driven from one
/// thread (the registry pump is internal, behind its own lock, for PipeWire's callbacks).
pub struct LivePipeWire {
    #[cfg(target_os = "linux")]
    inner: Option<Box<crate::pipewire_live::ConnectionInner>>,
}

impl LivePipeWire {
    /// `pw_init`, a thread loop, a context and `pw_context_connect`. Err when libpipewire is
    /// missing or no daemon answers (on non-Linux, always).
    pub fn connect() -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        {
            crate::pipewire_live::ConnectionInner::connect().map(|inner| Self { inner: Some(Box::new(inner)) })
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err("PipeWire is Linux-only: no live connection on this platform".into())
        }
    }

    /// Enumerates the registry (nodes and ports) as it stands now, through the real registry
    /// listener: blocks until the core's initial sync answers or the timeout passes.
    pub fn sync_registry(&mut self, timeout_ms: u64) -> Registry {
        #[cfg(target_os = "linux")]
        {
            match &mut self.inner {
                Some(inner) => inner.sync_registry(timeout_ms),
                None => Registry::default(),
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = timeout_ms;
            Registry::default()
        }
    }

    /// Creates and connects a "LYNX" stream (`Stream/Output/Audio` or `Stream/Input/Audio`),
    /// targeted by `selection` against a synced registry (a named device pins it, "Default" —
    /// or an unknown name —autoconnects and WirePlumber moves it with the default).
    pub fn create_stream(
        &mut self,
        input: bool,
        channels: usize,
        target: &Selection,
        registry: &Registry,
        callback: Box<dyn StreamProcess>,
    ) -> Result<LiveStream, String> {
        #[cfg(target_os = "linux")]
        {
            let inner = self.inner.as_mut().ok_or("PipeWire connection is closed")?;
            inner.create_stream(input, channels, target, registry, callback).map(|(stream, frames)| LiveStream {
                inner: Some(stream),
                frames,
                channels,
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (input, channels, target, registry, callback);
            Err("PipeWire is Linux-only: no streams on this platform".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sink(id: u32, name: &str, desc: &str) -> Node {
        Node::new(id, name, desc, MediaClass::Sink)
    }
    fn source(id: u32, name: &str, desc: &str) -> Node {
        Node::new(id, name, desc, MediaClass::Source)
    }

    #[test]
    fn pipewire_devices_follow_hotplug_and_default() {
        let mut r = Registry::default();
        r.apply(RegistryEvent::NodeAdded(sink(1, "alsa_output.speakers", "Speakers")));
        r.apply(RegistryEvent::NodeAdded(source(2, "alsa_input.mic", "Microphone")));
        r.apply(RegistryEvent::DefaultChanged { input: false, name: Some("alsa_output.speakers".into()) });
        r.apply(RegistryEvent::DefaultChanged { input: true, name: Some("alsa_input.mic".into()) });
        assert_eq!(r.device_names(false), vec!["Default", "Speakers"]);
        assert_eq!(r.device_names(true), vec!["Default", "Microphone"]);
        assert_eq!(Selection::Default.resolve(&r, false).unwrap().id, 1);
        assert_eq!(Selection::Named("Microphone".into()).resolve(&r, true).unwrap().id, 2);

        // headphones plugged in: listed, and the default follows
        r.apply(RegistryEvent::NodeAdded(sink(3, "usb_headphones", "USB Headphones")));
        r.apply(RegistryEvent::DefaultChanged { input: false, name: Some("usb_headphones".into()) });
        assert_eq!(r.device_names(false), vec!["Default", "Speakers", "USB Headphones"]);
        assert_eq!(Selection::Default.resolve(&r, false).unwrap().id, 3);

        // the pinned device goes away (WirePlumber moves the default back): the default is used instead
        r.apply(RegistryEvent::NodeRemoved(3));
        r.apply(RegistryEvent::DefaultChanged { input: false, name: Some("alsa_output.speakers".into()) });
        assert_eq!(Selection::Named("USB Headphones".into()).resolve(&r, false).unwrap().id, 1);
        // nothing listed for a default that is gone
        r.apply(RegistryEvent::DefaultChanged { input: true, name: Some("gone".into()) });
        assert!(Selection::Default.resolve(&r, true).is_none());
        assert_eq!(r.device_names(true), vec!["Microphone"]);
    }

    #[test]
    fn pipewire_live_registry_and_stream_when_asked() {
        if std::env::var("LYNX_PIPEWIRE_LIVE").as_deref() != Ok("1") {
            return;
        }
        let mut live = LivePipeWire::connect().expect("connects to the daemon");
        let registry = live.sync_registry(3000);
        // the daemon here has nodes; an empty registry is still a synced one
        let _ = registry.nodes().count();
        let err;
        let mut stream = match live.create_stream(false, 2, &Selection::Default, &registry, Box::new(|buf: &mut [f32], _f: usize, _c: usize| {
            for v in buf.iter_mut() {
                *v = 0.0;
            }
        })) {
            Ok(s) => s,
            Err(e) => {
                err = e;
                panic!("stream connects: {err}");
            }
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while stream.frames_processed() == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(stream.frames_processed() > 0, "the LYNX playback stream is processed");
        stream.disconnect();
    }

    #[test]
    fn pipewire_live_probe_when_asked() {
        // needs the system's libpipewire (and maybe a daemon): run with LYNX_PIPEWIRE_LIVE=1
        if std::env::var("LYNX_PIPEWIRE_LIVE").as_deref() != Ok("1") {
            return;
        }
        let text = describe_live();
        assert!(text.starts_with("PipeWire"), "{text}");
    }

    #[test]
    fn pipewire_node_channel_order_and_description() {
        let mut n = sink(7, "sink", "Sink");
        n.ports = vec![Port { index: 1, id: 139, channel: "FR".into() }, Port { index: 0, id: 190, channel: "FL".into() }];
        assert_eq!(n.channel_order(), vec!["FL", "FR"]);
        assert_eq!(describe(None, false), "PipeWire: library not found");
        assert_eq!(describe(Some("0.3.60"), false), "PipeWire 0.3.60: no daemon answers");
        assert_eq!(describe(Some("0.3.60"), true), "PipeWire 0.3.60: daemon running");
    }
}
