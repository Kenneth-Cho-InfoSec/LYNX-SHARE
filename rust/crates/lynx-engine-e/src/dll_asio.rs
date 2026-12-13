//! Port of the portable part of `src/engine/DllAsioDevice.{h,cpp}`: an ASIO driver loaded straight from its DLL,
//! and the start-up prewarm of the saved ASIO device.
//!
//! The DLL, the COM class factory and the ASIO driver itself are OS calls: they are behind [`AsioFactory`] /
//! [`AsioType`] / [`AsioDevice`]. What is here is LYNX's: the `path|{clsid}` spec, the type and device names, when
//! the built-in `lynx-asio.dll` is offered, and the prewarm's state machine (started / done / taken / quick init /
//! report) with its bounded wait.

use crate::audio_device::DeviceSetup;

pub const DLL_ASIO_TYPE_NAME: &str = "ASIO driver file";
pub const LYNX_ASIO_TYPE_NAME: &str = "LYNX ASIO";
pub const LYNX_ASIO_CLSID: &str = "{E987C593-898E-4557-BFE3-4288B0228718}";
pub const LYNX_ASIO_DLL: &str = "lynx-asio.dll";

/// What a `--asiodll` spec names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DllAsioSpec {
    pub path: String,
    pub clsid: String,
    pub type_name: String,
    pub device_name: String,
}

/// Strips surrounding whitespace and one pair of quotes (juce::String::unquoted).
fn unquoted(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

/// `spec` = "C:\\path\\driver.dll" or "C:\\path\\driver.dll|{CLSID}". Without a CLSID LYNX ASIO's own class id is
/// used by the driver. Empty `type_name` / `device_name` give "ASIO driver file" / the DLL's file name.
pub fn parse_spec(spec: &str, type_name: &str, device_name: &str) -> DllAsioSpec {
    let (path, clsid) = match spec.find('|') {
        Some(at) => (&spec[..at], spec[at + 1..].trim()),
        None => (spec, ""),
    };
    let path = unquoted(path);
    let file = path.rsplit(['/', '\\']).next().unwrap_or(&path);
    let file_stem = file.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or_else(|| file.to_string());
    DllAsioSpec {
        path,
        clsid: clsid.to_string(),
        type_name: if type_name.is_empty() { DLL_ASIO_TYPE_NAME.into() } else { type_name.into() },
        device_name: if device_name.is_empty() { file_stem.into() } else { device_name.into() },
    }
}

/// The built-in LYNX ASIO type when `lynx-asio.dll` sits next to the executable and LYNX ASIO is not registered.
pub fn built_in_lynx_asio(executable_dir: &str, dll_exists: bool, registered: bool) -> Option<DllAsioSpec> {
    if !dll_exists || registered {
        return None;
    }
    let sep = if executable_dir.contains('\\') { "\\" } else { "/" };
    let path = format!("{}{sep}{LYNX_ASIO_DLL}", executable_dir.trim_end_matches(['/', '\\']));
    Some(DllAsioSpec { path, clsid: String::new(), type_name: LYNX_ASIO_TYPE_NAME.into(), device_name: LYNX_ASIO_TYPE_NAME.into() })
}

// --- the driver behind the OS boundary ---------------------------------------------------------------------------

/// One ASIO device (the C++ `DllAsioDevice`).
pub trait AsioDevice: Send {}

/// One ASIO device type: its device list and making a device (JUCE's `AudioIODeviceType`).
pub trait AsioType: Send {
    fn type_name(&self) -> &str;
    fn scan(&mut self);
    fn device_names(&self) -> Vec<String>;
    fn create_device(&mut self, name: &str) -> Option<Box<dyn AsioDevice>>;
}

/// Makes the ASIO type (on Windows: the DLL / COM side).
pub trait AsioFactory {
    fn create_type(&self) -> Option<Box<dyn AsioType>>;
}

/// The prewarm of the saved ASIO device: JUCE's ASIO type is made and its device opened on a worker while the main
/// window is built. The worker is the caller's (`start` is the worker's body); the rest is the state.
#[derive(Default)]
pub struct Prewarm {
    started: bool,
    done: bool,
    taken: bool,
    quick_init: bool,
    name: String,
    report: String,
    asio_type: Option<Box<dyn AsioType>>,
    device: Option<Box<dyn AsioDevice>>,
}

impl Prewarm {
    /// `saved`: the saved setup; `asio_thread` / `quick_init`: LYNX_ASIO_THREAD / LYNX_ASIO_QUICK_INIT.
    /// False when there is nothing to prewarm (or it was started already): the caller does nothing.
    pub fn start(&mut self, factory: &dyn AsioFactory, saved: Option<&DeviceSetup>, asio_thread: bool, quick_init: bool) -> bool {
        if !asio_thread {
            return false;
        }
        let Some(saved) = saved else { return false };
        if saved.type_name != "ASIO" {
            return false;
        }
        let name = if !saved.output_device.is_empty() { saved.output_device.clone() } else { saved.input_device.clone() };
        if name.is_empty() || std::mem::replace(&mut self.started, true) {
            return false;
        }
        self.name = name.clone();
        // the worker's body:
        let mut asio_type = factory.create_type();
        if let Some(t) = asio_type.as_mut() {
            t.scan();
            if t.device_names().iter().any(|n| n == &name) {
                self.device = t.create_device(&name);
                self.quick_init = quick_init && self.device.is_some();
            }
        }
        self.asio_type = asio_type;
        self.done = true;
        true
    }

    /// The engine's device manager takes the prewarm once.
    pub fn take(&mut self) -> bool {
        if !self.started || std::mem::replace(&mut self.taken, true) {
            return false;
        }
        true
    }

    pub fn is_started(&self) -> bool {
        self.started
    }
    pub fn is_done(&self) -> bool {
        self.done
    }
    pub fn is_taken(&self) -> bool {
        self.taken
    }
    /// The prewarmed device was made without JUCE's start / stop at init and then failed to open: make it again.
    pub fn quick_init(&self) -> bool {
        self.quick_init && self.taken
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn report(&self) -> &str {
        &self.report
    }

    /// The bounded wait is over (`waited_ms`): on success the report is written and the prewarmed type/device are
    /// handed over; on a driver that never answered, the device is marked hung (`true`) and the ASIO type is made new.
    pub fn finish_wait(&mut self, made_ms: f64, waited_ms: f64, timeout_ms: i32) -> bool {
        if !self.done {
            self.report = format!("ASIO prewarm: {} did not answer within {:.1} s", self.name, timeout_ms as f64 / 1000.0);
            self.asio_type = None;
            self.device = None;
            return true; // hung
        }
        let made = if self.device.is_some() {
            if self.quick_init { " made (quick init) and opened in " } else { " made and opened in " }
        } else {
            " not made, "
        };
        self.report = format!("ASIO prewarm: {}{made}{made_ms:.0} ms, waited {waited_ms:.0} ms", self.name);
        false
    }

    /// The prewarmed type and device (after `take`).
    pub fn take_prewarmed(&mut self) -> (Option<Box<dyn AsioType>>, Option<Box<dyn AsioDevice>>) {
        (self.asio_type.take(), self.device.take())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeType {
        devices: Vec<String>,
        scanned: bool,
    }
    struct FakeDevice;
    impl AsioDevice for FakeDevice {}
    impl AsioType for FakeType {
        fn type_name(&self) -> &str {
            "ASIO"
        }
        fn scan(&mut self) {
            self.scanned = true;
        }
        fn device_names(&self) -> Vec<String> {
            self.devices.clone()
        }
        fn create_device(&mut self, name: &str) -> Option<Box<dyn AsioDevice>> {
            self.devices.iter().any(|n| n == name).then(|| Box::new(FakeDevice) as Box<dyn AsioDevice>)
        }
    }
    struct FakeFactory {
        devices: Vec<String>,
        answers: bool,
    }
    impl AsioFactory for FakeFactory {
        fn create_type(&self) -> Option<Box<dyn AsioType>> {
            self.answers.then(|| Box::new(FakeType { devices: self.devices.clone(), scanned: false }) as Box<dyn AsioType>)
        }
    }

    #[test]
    fn dll_asio_spec_parsing_and_built_in() {
        let s = parse_spec(r#"C:\drivers\foo.dll"#, "", "");
        assert_eq!(s.path, r"C:\drivers\foo.dll");
        assert_eq!(s.clsid, "");
        assert_eq!(s.type_name, DLL_ASIO_TYPE_NAME);
        assert_eq!(s.device_name, "foo");

        let s = parse_spec(r#" "C:\drivers\foo.dll" | {ABC} "#, "My ASIO", "My device");
        assert_eq!(s.path, r"C:\drivers\foo.dll");
        assert_eq!(s.clsid, "{ABC}");
        assert_eq!(s.type_name, "My ASIO");
        assert_eq!(s.device_name, "My device");

        assert!(built_in_lynx_asio("C:\\Program Files\\LYNX", false, false).is_none());
        assert!(built_in_lynx_asio("C:\\Program Files\\LYNX", true, true).is_none());
        let b = built_in_lynx_asio("C:\\Program Files\\LYNX", true, false).unwrap();
        assert_eq!(b.path, r"C:\Program Files\LYNX\lynx-asio.dll");
        assert_eq!(b.type_name, LYNX_ASIO_TYPE_NAME);
        assert_eq!(b.device_name, LYNX_ASIO_TYPE_NAME);
    }

    #[test]
    fn dll_asio_prewarm_state_machine() {
        let saved = DeviceSetup { type_name: "ASIO".into(), output_device: "FL Studio ASIO".into(), ..Default::default() };
        let factory = FakeFactory { devices: vec!["FL Studio ASIO".into()], answers: true };
        let mut p = Prewarm::default();
        assert!(!p.start(&factory, None, true, true));
        assert!(!p.start(&factory, Some(&saved), false, true)); // no ASIO thread
        assert!(p.start(&factory, Some(&saved), true, true));
        assert!(!p.start(&factory, Some(&saved), true, true)); // already started
        assert!(p.is_done());
        assert!(!p.finish_wait(300.0, 5.0, 10_000)); // answered
        assert!(p.report().contains("quick init"));
        assert!(p.take());
        assert!(!p.take());
        assert!(p.quick_init());
        let (t, d) = p.take_prewarmed();
        assert!(t.is_some() && d.is_some());
    }

    #[test]
    fn dll_asio_prewarm_times_out_and_is_marked_hung() {
        let saved = DeviceSetup { type_name: "ASIO".into(), output_device: "Hung".into(), ..Default::default() };
        let mut p = Prewarm::default();
        // a factory whose driver never comes back: the wait ends without `done`
        p.started = true;
        p.name = "Hung".into();
        assert!(p.finish_wait(0.0, 10_000.0, 10_000));
        assert!(p.report().contains("did not answer"));
        assert!(p.take_prewarmed().0.is_none());
        let _ = saved;
    }
}
