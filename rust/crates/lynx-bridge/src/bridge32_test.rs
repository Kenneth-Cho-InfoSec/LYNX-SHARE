//! The 32-bit bridge's end-to-end test (`src/engine/Bridge32Test.cpp`, `LYNX.exe --bridge32test`):
//! scan, open, play, automate, transport, state, sample rates and block sizes, editor and crash isolation,
//! writing `key=value` lines to a report file.
//!
//! The plugin and the bridge are behind [`TestBridge`] / [`TestPlugin`] (a real VST2 and the JUCE
//! instance are the SDK glue); everything the harness decides, checks and reports is here.

use std::time::{Duration, Instant};

use crate::base64;
use crate::plugin::PluginDescription;

/// The bridge's operations the harness drives.
pub trait TestBridge {
    fn bridge_supported(&self) -> bool;
    fn module_is_32bit(&mut self, plugin: &str) -> bool;
    fn bridge_executable(&self) -> String;
    fn bridge_exists(&self) -> bool;
    fn scan(&mut self, plugin: &str) -> Vec<PluginDescription>;
    fn set_env(&mut self, name: &str, value: &str);
    fn open(&mut self, description: &PluginDescription, sample_rate: f64, block_size: i32, state: &str) -> Result<Box<dyn TestPlugin>, String>;
    fn open_in_process(&mut self, path: &str) -> Option<Box<dyn TestPlugin>>;
    fn open_separate(&mut self, path: &str) -> Option<Box<dyn TestPlugin>>;
    fn cpu_ms(&mut self, pid: i32) -> f64;
    fn editor_supported(&self) -> bool;
    fn show_editor(&mut self, pid: i32, title: &str) -> bool;
    fn editor_shown(&mut self, pid: i32, title: &str) -> bool;
    fn close_editor(&mut self);
    fn process_alive(&mut self, pid: i32) -> bool;
}

/// One plugin instance the harness plays.
pub trait TestPlugin {
    fn pid(&self) -> i32;
    fn latency(&self) -> i32;
    fn parameter_count(&self) -> usize;
    fn has_editor(&self) -> bool;
    fn parameter_value(&self, index: usize) -> f32;
    fn set_parameter(&self, index: usize, value: f32);
    fn note_on(&mut self, key: i32, velocity: f32);
    fn render(&mut self, left: &mut [f32], right: &mut [f32], frames: usize);
    /// The host's position for the block (`setPlayHead`): `FixedHead` below.
    fn set_play_head(&mut self, position: Option<&PlayHeadInfo>);
    fn state(&self) -> Vec<u8>;
    fn is_dead(&self) -> bool;
    fn bridged32(&self) -> bool;
}

/// A play head position (`juce::AudioPlayHead::PositionInfo`) as the bridge test sets it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayHeadInfo {
    pub bpm: Option<f64>,
    pub ppq: Option<f64>,
    pub is_playing: bool,
    pub time_signature: Option<(i32, i32)>,
}

/// `FixedHead`: a fixed position (137 BPM, playing, beat 8, 3/4) so the test plugin reports the tempo it
/// read through `audioMasterGetTime` in its state.
pub fn fixed_head() -> PlayHeadInfo {
    PlayHeadInfo { bpm: Some(137.0), ppq: Some(8.0), is_playing: true, time_signature: Some((3, 4)) }
}

/// The test plugin's chunk inside a saved state: `'LXV2'`, gain, tempo / 1000.
pub fn read_chunk(state: &[u8]) -> Option<(f32, f32)> {
    if state.len() < 12 {
        return None;
    }
    for i in (0..=state.len() - 12).rev() {
        if &state[i..i + 4] == b"LXV2" {
            let gain = f32::from_le_bytes(state[i + 4..i + 8].try_into().unwrap());
            let tempo = f32::from_le_bytes(state[i + 8..i + 12].try_into().unwrap());
            return Some((gain, tempo));
        }
    }
    None
}

pub fn peak_of(left: &[f32], right: &[f32], n: usize) -> f32 {
    let mut peak = 0.0f32;
    for k in 0..n.min(left.len()) {
        peak = peak.max(left[k].abs()).max(right.get(k).copied().unwrap_or(0.0).abs());
    }
    peak
}

/// Zero crossings per second of the left channel: the sine's frequency.
pub fn frequency_of(left: &[f32], n: usize, rate: f64) -> f64 {
    let mut crossings = 0;
    for k in 1..n.min(left.len()) {
        if (left[k - 1] < 0.0) != (left[k] < 0.0) {
            crossings += 1;
        }
    }
    crossings as f64 * 0.5 * rate / n as f64
}

/// `bitsOf`: the proxy's third parameter says the plugin's bitness (`round(value * 64)`).
pub fn bits_of(plugin: &dyn TestPlugin) -> i32 {
    if plugin.parameter_count() > 2 { (plugin.parameter_value(2) * 64.0).round() as i32 } else { 0 }
}

#[derive(Default)]
struct Report {
    text: String,
    ok: bool,
}

impl Report {
    fn new() -> Self {
        Self { text: String::new(), ok: true }
    }

    fn line(&mut self, line: impl AsRef<str>) {
        self.text.push_str(line.as_ref());
        self.text.push('\n');
    }

    fn fail(&mut self, why: &str) {
        self.line(format!("FAILED: {why}"));
        self.ok = false;
    }
}

fn finish(report: &mut Report, path: &str) -> i32 {
    report.line(format!("result={}", if report.ok { "OK" } else { "FAILED" }));
    let _ = std::fs::write(path, &report.text);
    if report.ok { 0 } else { 1 }
}

/// Plays `total` frames in `block`-sized chunks; returns the wall time (ms) and the per-block times (us).
fn render_blocks(plugin: &mut dyn TestPlugin, left: &mut [f32], right: &mut [f32], total: usize, block: usize) -> (f64, Vec<f64>) {
    let start = Instant::now();
    let mut block_us = Vec::with_capacity(total.div_ceil(block));
    let mut done = 0;
    while done < total {
        let n = block.min(total - done);
        let b0 = Instant::now();
        plugin.render(&mut left[done..done + n], &mut right[done..done + n], n);
        block_us.push(b0.elapsed().as_secs_f64() * 1e6);
        done += n;
    }
    (start.elapsed().as_secs_f64() * 1000.0, block_us)
}

fn stats(mut values: Vec<f64>) -> (f64, f64, f64, f64) {
    values.sort_by(|a, b| a.total_cmp(b));
    let mean = if values.is_empty() { 0.0 } else { values.iter().sum::<f64>() / values.len() as f64 };
    let at = |f: f64| values.get(((values.len() as f64 * f) as usize).min(values.len().saturating_sub(1))).copied().unwrap_or(0.0);
    (mean, at(0.5), at(0.99), values.last().copied().unwrap_or(0.0))
}

/// The CPU time of this thread so far (ms); 0 where the platform has no clock for it.
fn thread_cpu_ms() -> f64 {
    #[cfg(unix)]
    {
        let mut ts: libc::timespec = unsafe { std::mem::zeroed() };
        // SAFETY: clock_gettime fills a timespec; CLOCK_THREAD_CPUTIME_ID is supported on POSIX systems.
        if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) } != 0 {
            return 0.0;
        }
        ts.tv_sec as f64 * 1000.0 + ts.tv_nsec as f64 / 1e6
    }
    #[cfg(not(unix))]
    {
        0.0
    }
}

fn time_it(host: &mut dyn TestBridge, plugin: &mut dyn TestPlugin, pid: i32, label: &str, report: &mut Report) -> f64 {
    let blocks = 48000 * 10 / 256;
    let child0 = host.cpu_ms(pid);
    let own0 = thread_cpu_ms();
    let mut left = [0.0f32; 256];
    let mut right = [0.0f32; 256];
    let start = Instant::now();
    for _ in 0..blocks {
        plugin.render(&mut left, &mut right, 256);
    }
    let wall = start.elapsed().as_secs_f64() * 1000.0;
    let child = host.cpu_ms(pid) - child0;
    let own = thread_cpu_ms() - own0;
    let us_per_block = wall * 1000.0 / blocks as f64;
    report.line(format!(
        "perf_{label}: us_per_block={us_per_block:.2} cpu_pct_of_realtime={:.3} (lynx {:.3} + child {:.3})",
        (own + child) / 100.0,
        own / 100.0,
        child / 100.0
    ));
    us_per_block
}

/// Runs the bridge test. Returns the process exit code (0 = OK, 1 = FAILED, 0 = SKIPPED).
/// `no_editor` is `--no-editor` (no window on screen for the editor step).
pub fn run(host: &mut dyn TestBridge, plugin_arg: &str, report_path: &str, compare_path: &str, no_editor: bool) -> i32 {
    let mut report = Report::new();
    if !host.bridge_supported() {
        report.line("result=SKIPPED (32-bit plugins are bridged on Windows x64 only)");
        let _ = std::fs::write(report_path, &report.text);
        return 0;
    }
    // `File::getCurrentWorkingDirectory().getChildFile (pluginArg)`: a relative path joins the cwd
    let plugin_path = {
        let path = std::path::Path::new(plugin_arg);
        if path.is_absolute() {
            plugin_arg.to_owned()
        } else {
            std::env::current_dir().map(|cwd| cwd.join(path).to_string_lossy().into_owned()).unwrap_or_else(|_| plugin_arg.to_owned())
        }
    };

    // 1. the module is 32-bit, the bridge is there; the scan describes it through the bridge
    let module = host.module_is_32bit(&plugin_path);
    let bridge = host.bridge_executable();
    let exists = host.bridge_exists();
    report.line(format!("module_32bit={} bridge={} exists={}", module as i32, bridge, exists as i32));
    if !module || !exists {
        report.fail("not a 32-bit module, or LYNX-bridge32.exe missing");
        // the C++ carries on into the scan (its FAILED line already marks the result)
    }
    let scan_start = Instant::now();
    let types = host.scan(&plugin_path);
    let scan_ms = scan_start.elapsed().as_secs_f64() * 1000.0;
    let mut scan_line = format!("scan_ms={scan_ms:.0} found={}", types.len());
    if types.is_empty() {
        report.line(&scan_line);
        report.fail("the bridge's scan found no plugin");
        return finish(&mut report, report_path);
    }
    let description = types[0].clone();
    let is32 = host.module_is_32bit(&description.file_or_identifier);
    scan_line.push_str(&format!(
        " name={} format={} instrument={} is32={}",
        description.name, description.plugin_format_name, description.is_instrument as i32, is32 as i32
    ));
    report.line(scan_line);

    // 2. open (48 kHz, LYNX's prepared block 4096): it runs in the bridge, as a 32-bit module
    host.set_env("LYNX_TEST_VST2_LATENCY", "64");
    let open_start = Instant::now();
    let opened = host.open(&description, 48000.0, 4096, "");
    let open_ms = open_start.elapsed().as_secs_f64() * 1000.0;
    host.set_env("LYNX_TEST_VST2_LATENCY", "0");
    let mut remote = match opened {
        Ok(plugin) => plugin,
        Err(error) => {
            report.fail(&format!("open: {error}"));
            return finish(&mut report, report_path);
        }
    };
    let pid = remote.pid();
    report.line(format!(
        "open_ms={open_ms:.0} bridged32={} plugin_bits={} latency={} params={} editor={} pid={pid}",
        remote.bridged32() as i32,
        bits_of(&*remote),
        remote.latency(),
        remote.parameter_count(),
        remote.has_editor() as i32
    ));
    if !remote.bridged32() || bits_of(&*remote) != 32 {
        report.fail("not running as a 32-bit plugin");
    }
    if remote.latency() != 64 {
        report.fail("latency not reported (64 expected)");
    }

    // 3. play a note (1 s, 512-sample blocks as the audio device would ask), timed per block
    let mut left = vec![0.0f32; 96000];
    let mut right = vec![0.0f32; 96000];
    let head = fixed_head();
    remote.set_play_head(Some(&head));
    remote.note_on(69, 1.0);
    let child_cpu0 = host.cpu_ms(pid);
    let own_cpu0 = thread_cpu_ms();
    let (render_ms, block_us) = render_blocks(&mut *remote, &mut left, &mut right, 48000, 512);
    let bridge_cpu_ms = host.cpu_ms(pid) - child_cpu0;
    let lynx_cpu_ms = thread_cpu_ms() - own_cpu0;
    let peak = peak_of(&left, &right, 48000);
    let hz = frequency_of(&left, 48000, 48000.0);
    let (mean, p50, p99, max) = stats(block_us);
    report.line(format!(
        "peak={peak} hz={hz:.1} render_1s_ms={render_ms:.1} block_us_mean={mean:.1} block_us_p50={p50:.1} \
         block_us_p99={p99:.1} block_us_max={max:.1} bridge_cpu_ms_per_s={bridge_cpu_ms:.1} lynx_thread_cpu_ms_per_s={lynx_cpu_ms:.1}"
    ));
    if peak < 0.3 || (hz - 440.0).abs() > 5.0 {
        report.fail("no / wrong sound (440 Hz sine expected)");
    }

    // 3b. cost per instance (10 s of 256-sample blocks): the bridged plugin, and optionally its 64-bit build
    let bridged_us = time_it(host, &mut *remote, pid, "bridge32", &mut report);
    if !compare_path.is_empty() {
        if let Some(mut local) = host.open_in_process(compare_path) {
            local.note_on(69, 1.0);
            let in_us = time_it(host, &mut *local, 0, "in_process64", &mut report);
            report.line(format!("bridge32_added_us_per_block={:.2}", bridged_us - in_us));
        }
        if let Some(mut separate) = host.open_separate(compare_path) {
            let sep_pid = separate.pid();
            separate.note_on(69, 1.0);
            time_it(host, &mut *separate, sep_pid, "separate_process64", &mut report);
        }
    }
    report.line("bridge32_added_latency_samples=0 (each block is processed in the bridge before the call returns)");

    // 4. automation: gain 0.5 -> 0.25 halves the sound; the transport reached the plugin (137 BPM)
    remote.set_parameter(0, 0.25);
    left.fill(0.0);
    right.fill(0.0);
    render_blocks(&mut *remote, &mut left, &mut right, 512, 512); // carries the change
    left.fill(0.0);
    right.fill(0.0);
    render_blocks(&mut *remote, &mut left, &mut right, 4800, 512);
    let automated = peak_of(&left, &right, 4800);
    let state = remote.state();
    let chunk = read_chunk(&state);
    report.line(format!(
        "automated_peak={automated} ratio={:.3} state_bytes={} state_gain={} state_tempo={:.2}",
        automated / peak.max(1e-6),
        state.len(),
        chunk.map(|c| c.0).unwrap_or(0.0),
        chunk.map(|c| c.1 * 1000.0).unwrap_or(0.0)
    ));
    if (automated / peak.max(1e-6) - 0.5).abs() > 0.05 {
        report.fail("parameter automation did not reach the plugin");
    }
    match chunk {
        Some((gain, tempo)) => {
            if (gain - 0.25).abs() > 1e-4 {
                report.fail("state does not carry the parameter");
            }
            if (tempo * 1000.0 - 137.0).abs() > 0.01 {
                report.fail("transport (tempo) did not reach the plugin");
            }
        }
        None => report.fail("state does not carry the parameter"),
    }

    // 5. state restore: a second bridged instance at 96 kHz (a sample-rate change re-creates plugins)
    let saved = base64::encode(&state);
    match host.open(&description, 96000.0, 4096, &saved) {
        Ok(mut second) => {
            let restored = second.parameter_value(0);
            second.note_on(69, 1.0);
            left.fill(0.0);
            right.fill(0.0);
            let mut done = 0;
            for n in [64, 333, 1024, 4096, 17, 2048] {
                second.render(&mut left[done..done + n], &mut right[done..done + n], n);
                done += n;
            }
            let hz96 = frequency_of(&left, done, 96000.0);
            report.line(format!("restored_gain={restored} rate96_hz={hz96:.1} frames={done} peak96={}", peak_of(&left, &right, done)));
            if (restored - 0.25).abs() > 1e-4 {
                report.fail("state not restored");
            }
            if (hz96 - 440.0).abs() > 6.0 {
                report.fail("wrong pitch at 96 kHz / odd blocks");
            }
        }
        Err(error) => report.fail(&format!("second instance: {error}")),
    }

    // 6. editor: the plugin's window opens in the bridge while LYNX's stand-in is on screen, and closes with it
    if !no_editor && host.editor_supported() && remote.has_editor() {
        let shown = host.show_editor(pid, &description.name) && host.editor_shown(pid, &description.name);
        left.fill(0.0);
        right.fill(0.0);
        render_blocks(&mut *remote, &mut left, &mut right, 4800, 512);
        let with_editor = peak_of(&left, &right, 4800);
        host.close_editor();
        let hidden = !host.editor_shown(pid, &description.name);
        report.line(format!("editor_shown={} editor_hidden={} peak_with_editor={with_editor}", shown as i32, hidden as i32));
        if !shown || !hidden || with_editor < 0.1 {
            report.fail("editor window not shown / not hidden, or no sound while it was open");
        }
    }

    // 7. a crashing 32-bit plugin takes only the bridge down
    host.set_env("LYNX_TEST_VST2_CRASH", "process");
    let crasher = host.open(&description, 48000.0, 4096, "");
    host.set_env("LYNX_TEST_VST2_CRASH", "");
    match crasher {
        Ok(mut p3) => {
            let pid3 = p3.pid();
            p3.note_on(69, 1.0);
            let start = Instant::now();
            let mut blocks = 0;
            while !p3.is_dead() && start.elapsed() < Duration::from_millis(5000) {
                p3.render(&mut left[..512], &mut right[..512], 512);
                blocks += 1;
            }
            let crash_ms = start.elapsed().as_secs_f64() * 1000.0;
            left.fill(0.0);
            right.fill(0.0);
            p3.render(&mut left[..4096], &mut right[..4096], 4096);
            let after = peak_of(&left, &right, 4096);
            left.fill(0.0);
            right.fill(0.0);
            remote.render(&mut left[..4800], &mut right[..4800], 4800);
            let others = peak_of(&left, &right, 4800);
            let bridge_gone = !host.process_alive(pid3);
            report.line(format!(
                "crash_dead={} crash_blocks={blocks} crash_ms={crash_ms:.0} crash_peak_after={after} \
                 other_instance_peak={others} crashed_bridge_gone={}",
                p3.is_dead() as i32,
                bridge_gone as i32
            ));
            if !p3.is_dead() || after != 0.0 || others < 0.1 || !bridge_gone {
                report.fail("crash not isolated");
            }
        }
        Err(error) => report.fail(&format!("crash instance: {error}")),
    }

    finish(&mut report, report_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    fn description() -> PluginDescription {
        PluginDescription {
            name: "LYNX Test Synth".into(),
            descriptive_name: "LYNX Test Synth".into(),
            plugin_format_name: "VST".into(),
            file_or_identifier: "synth32.dll".into(),
            unique_id: 1,
            num_output_channels: 2,
            is_instrument: true,
            ..Default::default()
        }
    }

    struct FakePlugin {
        pid: i32,
        rate: f64,
        hz: f64,
        phase: f64,
        gain: Arc<Mutex<f32>>,
        dead: Arc<AtomicBool>,
        death_after: Option<usize>,
        renders: usize,
        bridged32: bool,
        play_head: Option<PlayHeadInfo>,
    }

    impl FakePlugin {
        fn new(pid: i32, rate: f64, hz: f64, gain: Arc<Mutex<f32>>, dead: Arc<AtomicBool>, death_after: Option<usize>, bridged32: bool) -> Self {
            Self { pid, rate, hz, phase: 0.0, gain, dead, death_after, renders: 0, bridged32, play_head: None }
        }
    }

    impl TestPlugin for FakePlugin {
        fn pid(&self) -> i32 {
            self.pid
        }
        fn latency(&self) -> i32 {
            64
        }
        fn parameter_count(&self) -> usize {
            3
        }
        fn has_editor(&self) -> bool {
            true
        }
        fn parameter_value(&self, index: usize) -> f32 {
            match index {
                0 => *self.gain.lock().unwrap(),
                2 => 0.5, // 32 bits
                _ => 0.0,
            }
        }
        fn set_parameter(&self, index: usize, value: f32) {
            if index == 0 {
                *self.gain.lock().unwrap() = value;
            }
        }
        fn note_on(&mut self, _key: i32, _velocity: f32) {}
        fn set_play_head(&mut self, position: Option<&PlayHeadInfo>) {
            self.play_head = position.copied();
        }
        fn render(&mut self, left: &mut [f32], right: &mut [f32], frames: usize) {
            self.renders += 1;
            if self.death_after.is_some_and(|n| self.renders >= n) {
                self.dead.store(true, Ordering::Release);
            }
            let gain = *self.gain.lock().unwrap();
            for i in 0..frames {
                if self.dead.load(Ordering::Acquire) {
                    left[i] = 0.0;
                    right[i] = 0.0;
                } else {
                    let sample = (self.phase.sin() as f32) * gain;
                    left[i] = sample;
                    right[i] = sample;
                    self.phase += std::f64::consts::TAU * self.hz / self.rate;
                }
            }
        }
        fn state(&self) -> Vec<u8> {
            let mut state = b"LXV2".to_vec();
            state.extend_from_slice(&self.gain.lock().unwrap().to_le_bytes());
            // the tempo the plugin read from its play head, as the test plugin's chunk keeps it (tempo / 1000)
            let tempo = self.play_head.and_then(|head| head.bpm).unwrap_or(0.0) as f32 / 1000.0;
            state.extend_from_slice(&tempo.to_le_bytes());
            state
        }
        fn is_dead(&self) -> bool {
            self.dead.load(Ordering::Acquire)
        }
        fn bridged32(&self) -> bool {
            self.bridged32
        }
    }

    struct FakeBridge {
        supported: bool,
        module32: bool,
        hz: f64,
        next_pid: i32,
        alive: std::collections::HashMap<i32, Arc<AtomicBool>>,
        env: std::collections::HashMap<String, String>,
        editor: bool,
    }

    impl Default for FakeBridge {
        fn default() -> Self {
            Self {
                supported: true,
                module32: true,
                hz: 440.0,
                next_pid: 1000,
                alive: Default::default(),
                env: Default::default(),
                editor: false,
            }
        }
    }

    impl FakeBridge {
        fn make(&mut self, rate: f64, state: &str, bridged32: bool) -> Box<dyn TestPlugin> {
            let pid = self.next_pid;
            self.next_pid += 1;
            let dead = Arc::new(AtomicBool::new(false));
            self.alive.insert(pid, Arc::clone(&dead));
            let gain = Arc::new(Mutex::new(0.5f32));
            if let Some((saved, _)) = read_chunk(&base64::decode(state).unwrap_or_default()) {
                *gain.lock().unwrap() = saved;
            }
            let death_after = self.env.get("LYNX_TEST_VST2_CRASH").map(|v| if v == "process" { 3 } else { usize::MAX });
            Box::new(FakePlugin::new(pid, rate, self.hz, gain, dead, death_after, bridged32))
        }
    }

    impl TestBridge for FakeBridge {
        fn bridge_supported(&self) -> bool {
            self.supported
        }
        fn module_is_32bit(&mut self, _plugin: &str) -> bool {
            self.module32
        }
        fn bridge_executable(&self) -> String {
            "LYNX-bridge32.exe".into()
        }
        fn bridge_exists(&self) -> bool {
            true
        }
        fn scan(&mut self, _plugin: &str) -> Vec<PluginDescription> {
            vec![description()]
        }
        fn set_env(&mut self, name: &str, value: &str) {
            self.env.insert(name.to_owned(), value.to_owned());
        }
        fn open(&mut self, _description: &PluginDescription, sample_rate: f64, _block_size: i32, state: &str) -> Result<Box<dyn TestPlugin>, String> {
            Ok(self.make(sample_rate, state, true))
        }
        fn open_in_process(&mut self, _path: &str) -> Option<Box<dyn TestPlugin>> {
            Some(self.make(48000.0, "", false))
        }
        fn open_separate(&mut self, _path: &str) -> Option<Box<dyn TestPlugin>> {
            Some(self.make(48000.0, "", false))
        }
        fn cpu_ms(&mut self, _pid: i32) -> f64 {
            0.0
        }
        fn editor_supported(&self) -> bool {
            true
        }
        fn show_editor(&mut self, _pid: i32, _title: &str) -> bool {
            self.editor = true;
            true
        }
        fn editor_shown(&mut self, _pid: i32, _title: &str) -> bool {
            self.editor
        }
        fn close_editor(&mut self) {
            self.editor = false;
        }
        fn process_alive(&mut self, pid: i32) -> bool {
            self.alive.get(&pid).map(|dead| !dead.load(Ordering::Acquire)).unwrap_or(false)
        }
    }

    fn report_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("lynx-bridge32test-{}-{name}.txt", std::process::id()))
    }

    #[test]
    fn the_fixed_play_head_is_the_cpp_position() {
        // Bridge32Test.cpp FixedHead: 137 BPM, playing, beat 8, 3/4
        let head = fixed_head();
        assert_eq!(head.bpm, Some(137.0));
        assert_eq!(head.ppq, Some(8.0));
        assert!(head.is_playing);
        assert_eq!(head.time_signature, Some((3, 4)));
    }

    #[test]
    fn a_healthy_bridge_passes_every_step() {
        let path = report_path("ok");
        let mut host = FakeBridge::default();
        assert_eq!(run(&mut host, "synth32.dll", path.to_str().unwrap(), "", false), 0);
        let report = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(report.contains("result=OK"), "{report}");
        assert!(report.contains("scan_ms="), "{report}");
        assert!(report.contains("bridged32=1 plugin_bits=32 latency=64"), "{report}");
        let hz: f64 = report.split(" hz=").nth(1).unwrap().split_whitespace().next().unwrap().parse().unwrap();
        assert!((hz - 440.0).abs() < 2.0, "{report}");
        assert!(report.contains("ratio=0.500"), "{report}");
        assert!(report.contains("state_gain=0.25 state_tempo=137.00"), "{report}");
        assert!(report.contains("restored_gain=0.25"), "{report}");
        assert!(report.contains("bridge_cpu_ms_per_s="), "{report}");
        assert!(report.contains("lynx_thread_cpu_ms_per_s="), "{report}");
        assert!(report.contains("editor_shown=1 editor_hidden=1"), "{report}");
        assert!(report.contains("crash_dead=1"), "{report}");
        assert!(report.contains("other_instance_peak="), "{report}");
        assert!(report.contains("crashed_bridge_gone=1"), "{report}");
    }

    #[test]
    fn a_wrong_pitch_fails_the_report() {
        let path = report_path("pitch");
        let mut host = FakeBridge { hz: 220.0, ..Default::default() };
        assert_eq!(run(&mut host, "synth32.dll", path.to_str().unwrap(), "", false), 1);
        let report = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(report.contains("FAILED: no / wrong sound"), "{report}");
        assert!(report.contains("result=FAILED"), "{report}");
    }

    #[test]
    fn an_unsupported_build_is_skipped() {
        let path = report_path("skip");
        let mut host = FakeBridge { supported: false, ..Default::default() };
        assert_eq!(run(&mut host, "synth32.dll", path.to_str().unwrap(), "", false), 0);
        let report = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(report.contains("result=SKIPPED"));
    }

    #[test]
    fn the_compare_build_is_measured_too() {
        let path = report_path("compare");
        let mut host = FakeBridge::default();
        assert_eq!(run(&mut host, "synth32.dll", path.to_str().unwrap(), "synth64.dll", false), 0);
        let report = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(report.contains("perf_in_process64:"), "{report}");
        assert!(report.contains("perf_separate_process64:"), "{report}");
        assert!(report.contains("bridge32_added_us_per_block="), "{report}");
    }

    #[test]
    fn a_module_that_is_not_32bit_fails_but_the_scan_still_runs() {
        let path = report_path("not32");
        let mut host = FakeBridge { module32: false, ..Default::default() };
        assert_eq!(run(&mut host, "synth64.dll", path.to_str().unwrap(), "", false), 1);
        let report = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(report.contains("module_32bit=0"), "{report}");
        assert!(report.contains("FAILED: not a 32-bit module"), "{report}");
        assert!(report.contains("found=1"), "{report}"); // the C++ carries on into the scan
        assert!(report.contains("result=FAILED"), "{report}");
    }

    #[test]
    fn no_editor_skips_the_editor_step() {
        let path = report_path("noeditor");
        let mut host = FakeBridge::default();
        assert_eq!(run(&mut host, "synth32.dll", path.to_str().unwrap(), "", true), 0);
        let report = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(report.contains("result=OK"), "{report}");
        assert!(!report.contains("editor_shown="), "{report}");
    }

    #[test]
    fn the_helpers_read_the_test_plugins_output() {
        // a 440 Hz sine at 48 kHz: one second has 880 zero crossings
        let rate = 48000.0;
        let left: Vec<f32> = (0..48000).map(|i| (std::f64::consts::TAU * 440.0 * i as f64 / rate).sin() as f32).collect();
        assert!((frequency_of(&left, 48000, rate) - 440.0).abs() < 1.0);
        assert!((peak_of(&left, &left, 48000) - 1.0).abs() < 0.01);
        let state = [b'x', b'y', b'L', b'X', b'V', b'2', 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let (gain, tempo) = read_chunk(&state).unwrap();
        assert_eq!((gain, tempo), (0.0, 0.0));
        assert_eq!(read_chunk(b"short"), None);
    }
}
