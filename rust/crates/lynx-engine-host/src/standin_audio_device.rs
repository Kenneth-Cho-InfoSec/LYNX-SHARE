//! Port of `src/engine/StandInAudioDevice.h`: a stand-in audio device for the self-tests that play the
//! live engine without real audio hardware. Callbacks of `block` samples at `rate` from a thread of its
//! own, a few times faster than real time. No window, no driver.
//!
//! JUCE's `AudioIODevice` / `AudioIODeviceType` are replaced by [`Device`] / [`Type`] and the
//! [`Callback`] trait; the thread and the callback lock are the same.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Called on the device thread with each callback's output, as the engine wrote it.
pub type Tap = Arc<Mutex<dyn FnMut(&[Vec<f32>]) + Send>>;

/// JUCE's `AudioIODeviceCallback` surface the stand-in device calls.
pub trait Callback: Send {
    fn about_to_start(&mut self, sample_rate: f64, block_size: usize) {
        let _ = (sample_rate, block_size);
    }
    /// One block: `outputs` are the device's channel buffers (2 × `frames`).
    fn process(&mut self, outputs: &mut [&mut [f32]], frames: usize);
    fn stopped(&mut self) {}
}

struct State {
    opened: AtomicBool,
    exiting: AtomicBool,
    callback: Mutex<Option<Box<dyn Callback>>>,
    data: Mutex<Vec<Vec<f32>>>,
    outs: Mutex<Vec<bool>>,
    tap: Option<Tap>,
}

/// `Device` in the C++ header.
pub struct Device {
    name: String,
    type_name: String,
    rate: f64,
    block: usize,
    pause: Duration,
    state: Arc<State>,
    thread: Option<JoinHandle<()>>,
}

impl Device {
    pub fn new(sample_rate: f64, block_size: usize, pause_ms: u64, tap: Option<Tap>) -> Self {
        Self {
            name: "Stand-in device".to_owned(),
            type_name: "LYNX self-test".to_owned(),
            rate: sample_rate,
            block: block_size,
            pause: Duration::from_millis(pause_ms),
            state: Arc::new(State {
                opened: AtomicBool::new(false),
                exiting: AtomicBool::new(false),
                callback: Mutex::new(None),
                data: Mutex::new(vec![vec![0.0; block_size]; 2]),
                outs: Mutex::new(Vec::new()),
                tap,
            }),
            thread: None,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn type_name(&self) -> &str {
        &self.type_name
    }

    pub fn output_channel_names(&self) -> Vec<String> {
        vec!["Out 1".into(), "Out 2".into()]
    }
    pub fn input_channel_names(&self) -> Vec<String> {
        Vec::new()
    }
    pub fn available_sample_rates(&self) -> Vec<f64> {
        vec![self.rate]
    }
    pub fn available_buffer_sizes(&self) -> Vec<i32> {
        vec![self.block as i32]
    }
    pub fn default_buffer_size(&self) -> i32 {
        self.block as i32
    }

    pub fn open(&mut self, _ins: &[bool], outs: &[bool], _rate: f64, _size: i32) -> String {
        self.close();
        // the C++ keeps the lowest two bits and the highest, clearing the rest
        let mut mask = outs.to_vec();
        let highest = mask.iter().rposition(|b| *b).map(|i| i as i32).unwrap_or(0);
        for bit in 2..(highest - 1).max(0) as usize {
            if bit < mask.len() {
                mask[bit] = false;
            }
        }
        *self.state.outs.lock().unwrap_or_else(|e| e.into_inner()) = mask;
        *self.state.data.lock().unwrap_or_else(|e| e.into_inner()) = vec![vec![0.0; self.block]; 2];
        self.state.opened.store(true, Ordering::SeqCst);
        self.state.exiting.store(false, Ordering::SeqCst);
        let state = self.state.clone();
        let block = self.block;
        let pause = self.pause;
        self.thread = Some(thread::spawn(move || {
            while !state.exiting.load(Ordering::SeqCst) {
                {
                    let mut guard = state.callback.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(cb) = guard.as_mut() {
                        let mut data = state.data.lock().unwrap_or_else(|e| e.into_inner());
                        let (left, right) = data.split_at_mut(1);
                        let mut channels: [&mut [f32]; 2] = [&mut left[0], &mut right[0]];
                        cb.process(&mut channels, block);
                        if let Some(tap) = &state.tap {
                            let snapshot: Vec<Vec<f32>> = channels.iter().map(|c| c.to_vec()).collect();
                            (tap.lock().unwrap_or_else(|e| e.into_inner()))(&snapshot);
                        }
                    }
                }
                thread::sleep(pause);
            }
        }));
        String::new()
    }

    pub fn close(&mut self) {
        self.stop();
        self.state.exiting.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.state.opened.store(false, Ordering::SeqCst);
    }

    pub fn is_open(&self) -> bool {
        self.state.opened.load(Ordering::SeqCst)
    }

    pub fn start(&mut self, mut callback: Box<dyn Callback>) {
        if !self.is_open() {
            return;
        }
        callback.about_to_start(self.rate, self.block);
        *self.state.callback.lock().unwrap_or_else(|e| e.into_inner()) = Some(callback);
    }

    pub fn stop(&mut self) {
        let old = self.state.callback.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut cb) = old {
            cb.stopped();
        }
    }

    pub fn is_playing(&self) -> bool {
        self.state.callback.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    pub fn last_error(&self) -> String {
        String::new()
    }
    pub fn current_buffer_size(&self) -> i32 {
        self.block as i32
    }
    pub fn current_sample_rate(&self) -> f64 {
        self.rate
    }
    pub fn current_bit_depth(&self) -> i32 {
        32
    }
    pub fn active_output_channels(&self) -> Vec<bool> {
        self.state.outs.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn active_input_channels(&self) -> Vec<bool> {
        Vec::new()
    }
    pub fn output_latency(&self) -> i32 {
        self.block as i32
    }
    pub fn input_latency(&self) -> i32 {
        0
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.close();
    }
}

/// The device type that lists the one device.
pub struct Type {
    rate: f64,
    block: usize,
    pause_ms: u64,
    tap: Option<Tap>,
}

impl Type {
    pub fn new(sample_rate: f64, block_size: usize, pause_ms: u64, tap: Option<Tap>) -> Self {
        Self { rate: sample_rate, block: block_size, pause_ms, tap }
    }

    pub fn type_name(&self) -> &str {
        "LYNX self-test"
    }

    pub fn scan_for_devices(&self) {}

    pub fn device_names(&self, input: bool) -> Vec<String> {
        if input { Vec::new() } else { vec!["Stand-in device".to_owned()] }
    }

    pub fn default_device_index(&self, input: bool) -> i32 {
        if input { -1 } else { 0 }
    }

    pub fn has_separate_inputs_and_outputs(&self) -> bool {
        false
    }

    pub fn create_device(&self, output_name: &str, _input_name: &str) -> Option<Device> {
        if output_name == "Stand-in device" {
            Some(Device::new(self.rate, self.block, self.pause_ms, self.tap.clone()))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct Counter {
        blocks: Arc<AtomicUsize>,
        started: bool,
        stopped: bool,
    }

    impl Callback for Counter {
        fn about_to_start(&mut self, sample_rate: f64, block_size: usize) {
            assert_eq!(sample_rate, 48000.0);
            assert_eq!(block_size, 64);
            self.started = true;
        }
        fn process(&mut self, outputs: &mut [&mut [f32]], frames: usize) {
            for ch in outputs.iter_mut() {
                for v in ch[..frames].iter_mut() {
                    *v = 0.25;
                }
            }
            self.blocks.fetch_add(1, Ordering::SeqCst);
        }
        fn stopped(&mut self) {
            self.stopped = true;
        }
    }

    #[test]
    fn the_device_runs_callbacks_and_taps_them() {
        let tapped = Arc::new(AtomicUsize::new(0));
        let t = tapped.clone();
        let tap: Tap = Arc::new(Mutex::new(move |data: &[Vec<f32>]| {
            assert_eq!(data.len(), 2);
            assert_eq!(data[0][0], 0.25);
            t.fetch_add(1, Ordering::SeqCst);
        }));
        let ty = Type::new(48000.0, 64, 1, Some(tap));
        assert_eq!(ty.device_names(false), vec!["Stand-in device".to_owned()]);
        assert!(ty.device_names(true).is_empty());
        assert_eq!(ty.default_device_index(false), 0);
        assert!(ty.create_device("other", "").is_none());
        let mut device = ty.create_device("Stand-in device", "").unwrap();
        assert_eq!(device.open(&[], &[true, true], 48000.0, 64), "");
        assert!(device.is_open());
        let blocks = Arc::new(AtomicUsize::new(0));
        device.start(Box::new(Counter { blocks: blocks.clone(), started: false, stopped: false }));
        assert!(device.is_playing());
        std::thread::sleep(Duration::from_millis(40));
        device.stop();
        assert!(!device.is_playing());
        assert!(blocks.load(Ordering::SeqCst) > 0);
        assert!(tapped.load(Ordering::SeqCst) > 0);
        assert_eq!(device.current_sample_rate(), 48000.0);
        assert_eq!(device.current_buffer_size(), 64);
        assert_eq!(device.active_output_channels(), vec![true, true]);
        device.close();
        assert!(!device.is_open());
    }
}
