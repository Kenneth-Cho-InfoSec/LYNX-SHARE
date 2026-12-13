//! Port of the portable part of the audio device layer of `src/engine/AudioEngine.{h,cpp}`: enumeration and
//! selection, the buffer size choice, and the clock / latency figures.
//!
//! The C++ drives JUCE's `AudioDeviceManager` and `AudioIODevice` directly. Here the OS is behind [`DeviceBackend`]
//! / [`AudioDevice`] (a real driver implements them; [`FakeBackend`] is the stand-in the tests use), and this module
//! keeps what is LYNX's: the saved setup is tried first and the default device is opened when it fails, Linux
//! prefers PipeWire over JACK over ALSA, a fresh setup gets a buffer with room for heavy projects, and the latency
//! figures are the ones a take is compensated with.

use std::collections::HashMap;
use std::fmt;

use lynx_core::preferences::{preferred_linux_driver, safe_buffer_size};
use lynx_engine::take_recording::{self, Latency};

/// One open audio device, as the engine sees it.
pub trait AudioDevice: Send {
    fn type_name(&self) -> &str;
    fn name(&self) -> &str;
    fn is_open(&self) -> bool;
    fn open(&mut self, outputs: usize, sample_rate: f64, buffer: usize) -> Result<(), String>;
    fn close(&mut self);
    fn sample_rate(&self) -> f64;
    fn buffer_size(&self) -> usize;
    fn output_latency(&self) -> i32;
    fn input_latency(&self) -> i32;
    fn available_sample_rates(&self) -> Vec<f64>;
    fn available_buffer_sizes(&self) -> Vec<i32>;
    fn active_output_channels(&self) -> usize;
    fn active_input_channels(&self) -> usize;
}

/// The OS / driver side: the device types, their devices and making one.
pub trait DeviceBackend {
    fn type_names(&self) -> Vec<String>;
    fn device_names(&self, type_name: &str, input: bool) -> Vec<String>;
    fn create(&self, type_name: &str, device_name: &str) -> Option<Box<dyn AudioDevice>>;
}

/// The setup saved in `audio-device.xml` (the parts the engine uses).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceSetup {
    pub type_name: String,
    pub input_device: String,
    pub output_device: String,
    pub sample_rate: f64,
    pub buffer_size: i32,
}

impl DeviceSetup {
    pub fn is_empty(&self) -> bool {
        self.type_name.is_empty() && self.output_device.is_empty()
    }
}

/// What the recording settings say about latency (the parts `currentLatency` reads).
#[derive(Clone, Debug, Default)]
pub struct RecordingLatency {
    pub use_measured: bool,
    pub measured: HashMap<String, i32>,
    pub manual_offset: i32,
}

#[derive(Debug)]
pub enum OpenError {
    NoType(String),
    NoDevice(String),
    Driver(String),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::NoType(t) => write!(f, "no audio device type {t}"),
            OpenError::NoDevice(d) => write!(f, "no audio device {d}"),
            OpenError::Driver(e) => write!(f, "{e}"),
        }
    }
}

/// The engine's device manager: the open device and the setup it was opened with.
#[derive(Default)]
pub struct DeviceManager {
    pub setup: DeviceSetup,
    device: Option<Box<dyn AudioDevice>>,
}

impl DeviceManager {
    pub fn device(&self) -> Option<&dyn AudioDevice> {
        self.device.as_deref()
    }

    /// The setup key a measured latency belongs to ("" when no device is open).
    pub fn setup_key(&self) -> String {
        match &self.device {
            Some(d) => take_recording::setup_key(d.type_name(), &self.setup.output_device, &self.setup.input_device, d.sample_rate(), d.buffer_size() as i32),
            None => String::new(),
        }
    }

    /// Opens `setup`, or the backend's default output device when it fails or is empty. A saved setup that hung is
    /// skipped ([`open`] with `skip_saved`). Returns whether the saved setup was used.
    pub fn open(&mut self, backend: &dyn DeviceBackend, saved: Option<&DeviceSetup>, skip_saved: bool) -> Result<bool, OpenError> {
        if !skip_saved {
            if let Some(saved) = saved {
                if !saved.is_empty() {
                    match self.open_setup(backend, saved) {
                        Ok(()) => return Ok(true),
                        Err(_) => {
                            // the saved device is gone or would not open: the default one, as at a first start
                        }
                    }
                }
            }
        }
        let default = self.default_setup(backend);
        self.open_setup(backend, &default)?;
        Ok(false)
    }

    /// The first output device of the first type that has one.
    pub fn default_setup(&self, backend: &dyn DeviceBackend) -> DeviceSetup {
        for type_name in backend.type_names() {
            if let Some(name) = backend.device_names(&type_name, false).into_iter().next() {
                return DeviceSetup { type_name, output_device: name, sample_rate: 0.0, buffer_size: 0, ..Default::default() };
            }
        }
        DeviceSetup::default()
    }

    pub fn open_setup(&mut self, backend: &dyn DeviceBackend, setup: &DeviceSetup) -> Result<(), OpenError> {
        if !backend.type_names().iter().any(|t| t == &setup.type_name) {
            return Err(OpenError::NoType(setup.type_name.clone()));
        }
        let names = backend.device_names(&setup.type_name, false);
        let output = if setup.output_device.is_empty() || !names.iter().any(|n| n == &setup.output_device) {
            names.first().cloned().ok_or_else(|| OpenError::NoDevice(setup.type_name.clone()))?
        } else {
            setup.output_device.clone()
        };
        let mut device = backend.create(&setup.type_name, &output).ok_or_else(|| OpenError::NoDevice(output.clone()))?;
        let rate = if setup.sample_rate > 0.0 { setup.sample_rate } else { device.available_sample_rates().first().copied().unwrap_or(48000.0) };
        let buffer = if setup.buffer_size > 0 { setup.buffer_size as usize } else { device.available_buffer_sizes().first().copied().unwrap_or(512).max(1) as usize };
        device.open(2, rate, buffer).map_err(OpenError::Driver)?;
        if let Some(mut old) = self.device.take() {
            old.close();
        }
        self.setup = DeviceSetup { type_name: setup.type_name.clone(), input_device: setup.input_device.clone(), output_device: output, sample_rate: rate, buffer_size: buffer as i32 };
        self.device = Some(device);
        Ok(())
    }

    /// Settings > Audio's switch: the new setup; on a refused open the old device stays.
    pub fn switch(&mut self, backend: &dyn DeviceBackend, setup: &DeviceSetup) -> Result<(), OpenError> {
        let old = self.setup.clone();
        match self.open_setup(backend, setup) {
            Ok(()) => Ok(()),
            Err(e) => {
                let _ = self.open_setup(backend, &old);
                Err(e)
            }
        }
    }

    /// Linux: PipeWire, then JACK, then ALSA (the first with devices).
    pub fn choose_preferred_driver(&mut self, backend: &dyn DeviceBackend) -> Option<String> {
        let types: Vec<(String, bool)> = backend.type_names().into_iter().map(|t| {
            let has = !backend.device_names(&t, false).is_empty();
            (t, has)
        }).collect();
        let best = preferred_linux_driver(&types);
        (!best.is_empty() && best != self.setup.type_name).then_some(best)
    }

    /// No saved setup: a buffer with room for heavy projects (Settings > Audio changes it).
    pub fn choose_safe_buffer_size(&mut self, backend: &dyn DeviceBackend) -> Option<i32> {
        let device = self.device.as_ref()?;
        let current = device.buffer_size() as i32;
        let target = safe_buffer_size(&device.available_buffer_sizes(), current, device.sample_rate());
        if target > 0 && target != current {
            let mut setup = self.setup.clone();
            setup.buffer_size = target;
            let _ = self.switch(backend, &setup);
            Some(target)
        } else {
            None
        }
    }

    /// The latency a take is compensated with: the driver's input + output, the measured round trip when the setup
    /// has one, the manual offset and the Master's PDC.
    pub fn current_latency(&self, recording: &RecordingLatency, pdc: i32) -> Latency {
        let mut l = Latency::default();
        if let Some(d) = &self.device {
            l.driver_input = d.input_latency();
            l.driver_output = d.output_latency();
        }
        if recording.use_measured {
            if let Some(&m) = recording.measured.get(&self.setup_key()) {
                l.measured = m;
            }
        }
        l.manual = recording.manual_offset;
        l.pdc = pdc;
        l
    }
}

/// What is heard comes out one output buffer + the driver's output latency after it was rendered.
pub fn output_compensation_ms(buffer: usize, output_latency: i32, sample_rate: f64) -> f64 {
    1000.0 * (buffer as i64 + output_latency.max(0) as i64) as f64 / sample_rate.max(1.0)
}

/// The PDC plan's latency at the Master output, on top of the output compensation.
pub fn heard_latency_ms(output_compensation_ms: f64, pdc_samples: i32, sample_rate: f64) -> f64 {
    output_compensation_ms + if sample_rate > 0.0 { 1000.0 * pdc_samples.max(0) as f64 / sample_rate } else { 0.0 }
}

/// The device starts again at another sample rate (Settings > Audio, a driver panel) while takes are written.
pub fn rate_changed(old: f64, new: f64) -> bool {
    (new - old).abs() > 0.5
}

/// The callback gets the open channels only, in order: device channel -> callback index (-1 = not open).
pub fn channel_slots(active: &[bool], max: usize) -> Vec<i32> {
    let mut slots = vec![-1; max];
    let mut slot = 0;
    for c in 0..max.min(active.len()) {
        if active[c] {
            slots[c] = slot;
            slot += 1;
        }
    }
    slots
}

// --- a stand-in backend for the tests -----------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct FakeSpec {
    pub type_name: String,
    pub name: String,
    pub rate: f64,
    pub buffer: i32,
    pub outputs: usize,
    pub output_latency: i32,
    pub input_latency: i32,
    pub refuses: bool,
}

impl FakeSpec {
    pub fn new(type_name: &str, name: &str, rate: f64, buffer: i32, outputs: usize) -> Self {
        Self { type_name: type_name.into(), name: name.into(), rate, buffer, outputs, output_latency: 0, input_latency: 0, refuses: false }
    }
}

#[derive(Default)]
pub struct FakeBackend {
    pub devices: Vec<FakeSpec>,
}

struct FakeDevice {
    spec: FakeSpec,
    open: bool,
    rate: f64,
    buffer: usize,
    outputs: usize,
}

impl AudioDevice for FakeDevice {
    fn type_name(&self) -> &str {
        &self.spec.type_name
    }
    fn name(&self) -> &str {
        &self.spec.name
    }
    fn is_open(&self) -> bool {
        self.open
    }
    fn open(&mut self, outputs: usize, sample_rate: f64, buffer: usize) -> Result<(), String> {
        if self.spec.refuses {
            return Err("the stand-in refuses to open".into());
        }
        self.rate = if sample_rate > 0.0 { sample_rate } else { self.spec.rate };
        self.buffer = if buffer > 0 { buffer } else { self.spec.buffer.max(1) as usize };
        self.outputs = outputs.min(self.spec.outputs).max(1);
        self.open = true;
        Ok(())
    }
    fn close(&mut self) {
        self.open = false;
    }
    fn sample_rate(&self) -> f64 {
        self.rate
    }
    fn buffer_size(&self) -> usize {
        self.buffer
    }
    fn output_latency(&self) -> i32 {
        self.spec.output_latency
    }
    fn input_latency(&self) -> i32 {
        self.spec.input_latency
    }
    fn available_sample_rates(&self) -> Vec<f64> {
        vec![self.spec.rate, self.spec.rate * 2.0]
    }
    fn available_buffer_sizes(&self) -> Vec<i32> {
        vec![self.spec.buffer, self.spec.buffer * 2]
    }
    fn active_output_channels(&self) -> usize {
        self.outputs
    }
    fn active_input_channels(&self) -> usize {
        0
    }
}

impl DeviceBackend for FakeBackend {
    fn type_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for d in &self.devices {
            if !names.contains(&d.type_name) {
                names.push(d.type_name.clone());
            }
        }
        names
    }
    fn device_names(&self, type_name: &str, input: bool) -> Vec<String> {
        if input {
            return Vec::new();
        }
        self.devices.iter().filter(|d| d.type_name == type_name).map(|d| d.name.clone()).collect()
    }
    fn create(&self, type_name: &str, device_name: &str) -> Option<Box<dyn AudioDevice>> {
        let spec = self.devices.iter().find(|d| d.type_name == type_name && d.name == device_name)?.clone();
        Some(Box::new(FakeDevice { rate: spec.rate, buffer: spec.buffer.max(1) as usize, outputs: spec.outputs, spec, open: false }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backend() -> FakeBackend {
        FakeBackend {
            devices: vec![
                FakeSpec::new("PipeWire", "System default", 48000.0, 1024, 2),
                FakeSpec::new("ALSA", "default", 44100.0, 512, 2),
                FakeSpec::new("ALSA", "hw:1", 96000.0, 256, 8),
            ],
        }
    }

    #[test]
    fn device_saved_setup_else_default_and_refused_switch_keeps_the_old() {
        let b = backend();
        let mut m = DeviceManager::default();
        let saved = DeviceSetup { type_name: "ALSA".into(), output_device: "hw:1".into(), sample_rate: 96000.0, buffer_size: 256, ..Default::default() };
        assert!(m.open(&b, Some(&saved), false).unwrap());
        assert_eq!(m.device().unwrap().name(), "hw:1");
        assert_eq!(m.device().unwrap().sample_rate(), 96000.0);
        assert_eq!(m.device().unwrap().buffer_size(), 256);
        assert_eq!(m.setup_key(), "ALSA|hw:1||96000|256");

        // the saved device is gone: the default opens
        let gone = DeviceSetup { type_name: "ASIO".into(), output_device: "X".into(), ..Default::default() };
        assert!(!m.open(&b, Some(&gone), false).unwrap());
        assert_eq!(m.device().unwrap().name(), "System default");

        // a device that refuses to open: the old one stays
        let mut b2 = backend();
        b2.devices[2].refuses = true;
        let refused = DeviceSetup { type_name: "ALSA".into(), output_device: "hw:1".into(), sample_rate: 96000.0, buffer_size: 256, ..Default::default() };
        assert!(m.switch(&b2, &refused).is_err());
        assert_eq!(m.device().unwrap().name(), "System default");
        assert_eq!(m.device().unwrap().sample_rate(), 48000.0);
    }

    #[test]
    fn device_preferred_driver_and_safe_buffer() {
        let b = backend();
        let mut m = DeviceManager::default();
        m.open(&b, None, false).unwrap();
        assert_eq!(m.choose_preferred_driver(&b), None); // already on PipeWire: no change
        assert_eq!(m.choose_safe_buffer_size(&b), None); // 1024 is enough at 48 kHz

        // on ALSA, PipeWire is preferred
        let alsa = DeviceSetup { type_name: "ALSA".into(), output_device: "default".into(), ..Default::default() };
        m.open(&b, Some(&alsa), false).unwrap();
        assert_eq!(m.choose_preferred_driver(&b), Some("PipeWire".into()));

        // a small buffer gets raised to the safe one for the rate
        let small = FakeBackend { devices: vec![FakeSpec::new("ALSA", "default", 96000.0, 512, 2)] };
        let mut m2 = DeviceManager::default();
        m2.open(&small, None, false).unwrap();
        assert_eq!(m2.choose_safe_buffer_size(&small), Some(1024));
        assert_eq!(m2.device().unwrap().buffer_size(), 1024);
    }

    #[test]
    fn device_latency_and_clock_figures() {
        let mut b = backend();
        b.devices[0].input_latency = 100;
        b.devices[0].output_latency = 200;
        let mut m = DeviceManager::default();
        m.open(&b, None, false).unwrap();
        let key = m.setup_key();
        let mut rec = RecordingLatency { use_measured: true, manual_offset: 10, ..Default::default() };
        rec.measured.insert(key, 400);
        let l = m.current_latency(&rec, 50);
        assert_eq!((l.driver_input, l.driver_output, l.measured, l.manual, l.pdc), (100, 200, 400, 10, 50));
        assert_eq!(l.total(), 460); // the measured round trip stands in for driver in + out

        // 480 samples at 48 kHz + 200 samples driver latency = 14.17 ms; + PDC 480 = another 10 ms
        let comp = output_compensation_ms(480, 200, 48000.0);
        assert!((comp - 14.166666).abs() < 1e-4);
        assert!((heard_latency_ms(comp, 480, 48000.0) - 24.166666).abs() < 1e-4);

        // a rate change ends the takes; the open channels are passed in order
        assert!(rate_changed(48000.0, 44100.0));
        assert!(!rate_changed(48000.0, 48000.2));
        assert_eq!(channel_slots(&[false, true, false, true], 4), vec![-1, 0, -1, 1]);
        assert_eq!(channel_slots(&[true, true], 4), vec![0, 1, -1, -1]);
    }
}
