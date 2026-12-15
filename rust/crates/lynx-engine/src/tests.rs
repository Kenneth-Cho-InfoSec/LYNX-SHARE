//! Unit tests derived from the C++ suite (`tests/*Tests.inc`) and the ported modules' edge cases.

use crate::audio_capture::AudioCapture;
use crate::overload_guard::OverloadGuard;
use crate::stretch_defer::{self, Queue};
use crate::worker_pool::WorkerPool;
use std::any::Any;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;

// ---------------------------------------------------------------- StretchDefer (tests/StretchDefer190unTests.inc)

fn render_of(value: i32) -> stretch_defer::Render {
    Box::new(move |_: &AtomicBool| -> stretch_defer::Result {
        Some(Arc::new(value) as Arc<dyn Any + Send + Sync>)
    })
}

fn value_of(r: &stretch_defer::Result) -> i32 {
    *r.as_ref().unwrap().downcast_ref::<i32>().unwrap()
}

#[test]
fn stretchdefer_queue_debounces_a_drag() {
    let mut q = Queue::new(150.0);
    for k in 0..20 {
        assert_eq!(
            q.request(7, &format!("bpm{}", 122 + k), render_of(k), 50.0 * k as f64),
            stretch_defer::Answer::Deferred
        );
    }
    assert_eq!(q.waiting_count(), 1);
    let mut due = 0.0;
    assert!(q.next(950.0 + 149.0, Some(&mut due)).is_none());
    assert!(due > 0.0 && due <= 1.0 + 1.0e-9);
    let job = q.next(1100.0, None).expect("due");
    assert_eq!(job.key, "bpm141");
    assert_eq!(job.channel, 7);
    assert_eq!(q.counts().started, 1);
    assert!(q.is_running());
    assert!(q.next(5000.0, None).is_none());
    // the same request again while it renders: nothing new waits, it stays deferred
    assert_eq!(q.request(7, "bpm141", render_of(0), 1200.0), stretch_defer::Answer::Deferred);
    assert_eq!(q.waiting_count(), 0);
    let result = (job.render)(&job.cancelled);
    assert!(q.finished(&job, result));
    assert!(q.idle() && q.has_results());
    let serial = q.begin_publish();
    assert_eq!(q.request(7, "bpm141", render_of(0), 1300.0), stretch_defer::Answer::Ready);
    q.end_publish(serial);
    assert!(!q.has_results());
    assert_eq!(q.counts().ready_hits, 1);
    assert_eq!(q.counts().kept, 1);
    assert_eq!(q.counts().cancelled, 0);
}

#[test]
fn stretchdefer_queue_cancels_a_superseded_render() {
    let mut q = Queue::new(100.0);
    q.request(1, "a", render_of(1), 0.0);
    let first = q.next(100.0, None).expect("first");
    assert_eq!(first.key, "a");
    assert!(!first.cancelled.load(Ordering::Relaxed));
    assert_eq!(q.request(1, "b", render_of(2), 150.0), stretch_defer::Answer::Deferred);
    assert!(first.cancelled.load(Ordering::Relaxed));
    assert!(!q.finished(&first, Some(Arc::new(1) as Arc<dyn Any + Send + Sync>)));
    assert!(!q.has_results() && q.counts().cancelled == 1);
    assert!(q.next(200.0, None).is_none());
    let second = q.next(250.0, None).expect("second");
    assert_eq!(second.key, "b");
    assert!(q.finished(&second, Some(Arc::new(2) as Arc<dyn Any + Send + Sync>)));
    assert_eq!(q.request(1, "c", render_of(3), 400.0), stretch_defer::Answer::Deferred);
    assert!(!q.has_results());
    let third = q.next(500.0, None).expect("third");
    assert!(q.finished(&third, Some(Arc::new(3) as Arc<dyn Any + Send + Sync>)));
    assert_eq!(q.request(2, "x", render_of(4), 510.0), stretch_defer::Answer::Deferred);
    assert_eq!(q.request(1, "c", render_of(3), 520.0), stretch_defer::Answer::Ready);
    let fourth = q.next(700.0, None).expect("fourth");
    assert_eq!(fourth.channel, 2);
    assert!(!q.finished(&fourth, None));
    q.request(3, "y", render_of(5), 800.0);
    let fifth = q.next(900.0, None).expect("fifth");
    q.request(4, "z", render_of(6), 950.0);
    q.clear();
    assert!(fifth.cancelled.load(Ordering::Relaxed));
    assert_eq!(q.waiting_count(), 0);
    assert!(!q.has_results());
}

#[test]
fn stretchdefer_queue_keeps_results_across_publishes() {
    let mut q = Queue::new(0.0);
    q.request(1, "a", render_of(1), 0.0);
    q.request(2, "b", render_of(2), 0.0);
    let a = q.next(1.0, None).expect("a");
    assert!(q.finished(&a, Some(Arc::new(1) as Arc<dyn Any + Send + Sync>)));
    let publish = q.begin_publish();
    let b = q.next(2.0, None).expect("b");
    assert!(q.finished(&b, Some(Arc::new(2) as Arc<dyn Any + Send + Sync>)));
    q.end_publish(publish);
    assert_eq!(q.request(1, "a", render_of(1), 3.0), stretch_defer::Answer::Deferred);
    assert_eq!(q.request(2, "b", render_of(2), 3.0), stretch_defer::Answer::Ready);
}

#[test]
fn stretchdefer_result_values_round_trip() {
    let mut q = Queue::new(0.0);
    q.request(1, "a", render_of(42), 0.0);
    let job = q.next(0.0, None).expect("job");
    let result = (job.render)(&job.cancelled);
    assert_eq!(value_of(&result), 42);
    assert!(q.finished(&job, result));
}

// ---------------------------------------------------------------- OverloadGuard (tests/Perf190osTests.inc)

struct GuardRun {
    g: OverloadGuard,
    now: f64,
    pulse: f64,
}

impl GuardRun {
    const BUDGET: f64 = 64.0 / 48.0;
    fn new() -> Self {
        let r = Self {
            g: OverloadGuard::new(),
            now: 1000.0,
            pulse: 1000.0,
        };
        r.g.ui_pulse(r.now);
        r
    }
    /// Runs `ms` of callbacks; returns the time of the first callback after which the guard was off (-1: never).
    fn run(&mut self, ms: f64, used: f64, playing: bool, ui_ok: bool) -> f64 {
        let mut off_at = -1.0;
        let end = self.now + ms;
        while self.now < end {
            if ui_ok && self.now - self.pulse >= 33.0 {
                self.pulse = self.now;
                self.g.ui_pulse(self.pulse);
            }
            let y = self.g.after_callback(self.now, used, Self::BUDGET, playing);
            if off_at < 0.0 && !self.g.engaged() {
                off_at = self.now;
            }
            self.now += Self::BUDGET.max(used) + y;
        }
        off_at
    }
}

#[test]
fn overload_guard_lets_go_at_once_when_the_transport_stops() {
    use crate::overload_guard::Reason;
    let mut r = GuardRun::new();
    r.run(600.0, 2.0 * GuardRun::BUDGET, true, false);
    assert!(r.g.engaged());
    assert_eq!(r.g.times_engaged(), 1);
    assert_eq!(r.g.state_tag(), 1);
    let stop_at = r.now;
    assert_eq!(r.g.after_callback(r.now, 2.0 * GuardRun::BUDGET, GuardRun::BUDGET, false), 0.0);
    assert!(!r.g.engaged());
    assert_eq!(r.g.last_release_reason(), Reason::ReleasedOnStop);
    assert_eq!(r.g.last_release_at_ms(), stop_at);
    assert_eq!(r.g.state_tag(), 0);
    r.now += 2.0 * GuardRun::BUDGET;
    let yielded_before = r.g.yielded_ms();
    r.run(2500.0, 2.0 * GuardRun::BUDGET, false, false);
    assert!(!r.g.engaged());
    assert_eq!(r.g.times_engaged(), 1);
    assert_eq!(r.g.yielded_ms(), yielded_before);
    r.run(1000.0, 2.0 * GuardRun::BUDGET, false, false);
    assert!(r.g.engaged());
    assert_eq!(r.g.times_engaged(), 2);
    r.run(300.0, 2.0 * GuardRun::BUDGET, true, false);
    assert!(r.g.engaged());
    r.g.after_callback(r.now, 2.0 * GuardRun::BUDGET, GuardRun::BUDGET, false);
    assert!(!r.g.engaged());
    assert_eq!(r.g.last_release_reason(), Reason::ReleasedOnStop);

    let mut idle = GuardRun::new();
    idle.run(600.0, 2.0 * GuardRun::BUDGET, false, false);
    assert!(idle.g.engaged());
}

#[test]
fn overload_guard_lets_go_within_1_s_of_the_overloads_end_while_playing() {
    use crate::overload_guard::Reason;
    for heavy in [2.0, 5.0, 12.0] {
        let mut r = GuardRun::new();
        r.run(2000.0, heavy * GuardRun::BUDGET, true, false);
        assert!(r.g.engaged());
        let clear_at = r.now;
        let off_at = r.run(3000.0, 0.5 * GuardRun::BUDGET, true, false);
        assert!(off_at > clear_at && off_at - clear_at < 1000.0);
        assert_eq!(r.g.last_release_reason(), Reason::ReleasedOnLoad);
        let lag = r.g.last_release_lag_ms();
        assert!(lag > 0.0 && lag < 1000.0);
        assert!((lag - (off_at - clear_at)).abs() < 2.0 * GuardRun::BUDGET);
        assert!(!r.g.engaged() && r.g.times_engaged() == 1);
    }
    let mut deep = GuardRun::new();
    deep.run(1000.0, 60.0, true, false);
    assert!(deep.g.engaged());
}

#[test]
fn overload_guard_parses_configuration_and_keeps_missing_keys() {
    let mut g = OverloadGuard::new();
    g.configure(Some("share=1,min=0.5,max=8,window=100,late=50,release=1500"));
    assert_eq!(g.params().yield_share, 1.0);
    assert_eq!(g.params().min_yield_ms, 0.5);
    assert_eq!(g.params().max_yield_ms, 8.0);
    assert_eq!(g.params().release_ms, 1500.0);
    g.configure(Some("ui=0"));
    assert!(!g.params().need_ui_late);
    assert_eq!(g.params().release_ms, 1500.0);
    g.configure(None);
    assert_eq!(g.params().window_ms, 100.0);
}

#[test]
fn overload_guard_does_not_yield_while_recording_audio() {
    let mut g = OverloadGuard::new();
    g.ui_pulse(1.0);
    let mut now = 1.0;
    while now < 700.0 {
        g.after_callback(now, 4.0, 1.0, true);
        now += 5.0;
    }
    assert!(g.engaged());
    g.set_recording_audio(true);
    assert_eq!(g.after_callback(now, 4.0, 1.0, true), 0.0);
    assert!(!g.engaged());
}

// ---------------------------------------------------------------- AudioCapture

#[test]
fn audio_capture_pushes_only_the_chosen_source() {
    let cap = AudioCapture::new();
    cap.set_source(3);
    let left = [0.25f32, 0.5, 0.75];
    let right = [-0.25f32, -0.5, -0.75];
    cap.push(2, &left, Some(&right), 3); // not the chosen source
    cap.push(3, &left, Some(&right), 3);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    assert_eq!(cap.pull(&mut l, &mut r), 3);
    assert_eq!(l, left);
    assert_eq!(r, right);
    assert_eq!(cap.dropped_frames(), 0);
    // mono: r may equal l
    cap.push(3, &left, None, 3);
    l.clear();
    r.clear();
    assert_eq!(cap.pull(&mut l, &mut r), 3);
    assert_eq!(l, left);
    assert_eq!(r, left);
    // silence keeps the timing
    cap.push_silence(3, 300);
    l.clear();
    r.clear();
    assert_eq!(cap.pull(&mut l, &mut r), 300);
    assert!(l.iter().all(|&v| v == 0.0) && r.iter().all(|&v| v == 0.0));
}

// ---------------------------------------------------------------- WorkerPool (tests/Spin190kbTests.inc)

#[test]
fn worker_pool_runs_every_index_once() {
    let pool = WorkerPool::new(4, None);
    let sum = Arc::new(AtomicI32::new(0));
    for _ in 0..50 {
        let s = sum.clone();
        pool.parallel_for(64, move |i| {
            s.fetch_add(i as i32 + 1, Ordering::Relaxed);
        });
        pool.park();
        // (the C++ test): longer than any spin, so the workers sleep and wake - and count their spins
        std::thread::sleep(std::time::Duration::from_micros(500));
    }
    assert_eq!(sum.load(Ordering::Relaxed), 50 * (64 * 65 / 2));
    let stats = pool.stats();
    assert_eq!(stats.rounds, 50);
    assert!(stats.spins > 0);
}

#[test]
fn worker_pool_await_notify_task_graph_runs_each_position_once() {
    // five chains of six tasks, a fan-in of four and a last task; each position waits for the task pushed into it.
    const N: usize = 40;
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); N];
    let mut indegree = vec![0usize; N];
    for i in 5..35 {
        next[i - 5].push(i);
        indegree[i] += 1;
    }
    for i in 30..35 {
        for j in 35..39 {
            next[i].push(j);
            indegree[j] += 1;
        }
    }
    for j in 35..39 {
        next[j].push(39);
        indegree[39] += 1;
    }
    let pool = Arc::new(WorkerPool::new(4, None));
    let slots: Arc<Vec<AtomicI32>> = Arc::new((0..N).map(|_| AtomicI32::new(0)).collect());
    let pending: Arc<Vec<AtomicI32>> = Arc::new((0..N).map(|_| AtomicI32::new(0)).collect());
    let ran: Arc<Vec<AtomicI32>> = Arc::new((0..N).map(|_| AtomicI32::new(0)).collect());
    let pushed = Arc::new(AtomicI32::new(0));
    let next = Arc::new(next);
    let indegree = Arc::new(indegree);
    for _ in 0..100 {
        for i in 0..N {
            pending[i].store(indegree[i] as i32, Ordering::Relaxed);
            slots[i].store(0, Ordering::Relaxed);
            ran[i].store(0, Ordering::Relaxed);
        }
        let mut roots = 0;
        for i in 0..N {
            if indegree[i] == 0 {
                slots[roots].store(i as i32 + 1, Ordering::Relaxed);
                roots += 1;
            }
        }
        pushed.store(roots as i32, Ordering::Relaxed);
        {
            let inner_pool = pool.clone();
            let slots = slots.clone();
            let pending = pending.clone();
            let ran = ran.clone();
            let pushed = pushed.clone();
            let next = next.clone();
            pool.parallel_for(N as i32, move |position| {
                let mut id = 0;
                inner_pool.r#await(position as i32, || {
                    id = slots[position].load(Ordering::Acquire);
                    id != 0
                });
                let id = (id - 1) as usize;
                ran[id].fetch_add(1, Ordering::Relaxed);
                for &j in &next[id] {
                    if pending[j].fetch_sub(1, Ordering::Relaxed) == 1 {
                        let at = pushed.fetch_add(1, Ordering::Relaxed);
                        slots[at as usize].store(j as i32 + 1, Ordering::Release);
                        inner_pool.notify(at);
                    }
                }
            });
        }
        pool.park();
        for i in 0..N {
            assert_eq!(ran[i].load(Ordering::Relaxed), 1, "position {i}");
        }
    }
}

#[test]
fn worker_pool_tuning_parses_specs_and_keeps_missing_keys() {
    let t = crate::worker_pool::tuning();
    t.apply(Some("spin=20,dry=2,adaptive=0,wait=0,waitspin=5"));
    assert_eq!(t.worker_spin_micros.load(Ordering::Relaxed), 20);
    assert_eq!(t.dry_spin_micros.load(Ordering::Relaxed), 2);
    assert!(!t.adaptive_spin.load(Ordering::Relaxed));
    assert_eq!(t.wait_mode.load(Ordering::Relaxed), 0);
    assert_eq!(t.wait_spin_micros.load(Ordering::Relaxed), 5);
    t.apply(Some("wait=1"));
    assert_eq!(t.wait_mode.load(Ordering::Relaxed), 1);
    assert_eq!(t.worker_spin_micros.load(Ordering::Relaxed), 20);
    t.apply(Some("wait=7,spin=-3,waitspin=99999"));
    assert_eq!(t.wait_mode.load(Ordering::Relaxed), 2);
    assert_eq!(t.worker_spin_micros.load(Ordering::Relaxed), 0);
    assert_eq!(t.wait_spin_micros.load(Ordering::Relaxed), 10000);
    t.apply(Some("nonsense,adaptive=1,,"));
    assert!(t.adaptive_spin.load(Ordering::Relaxed));
    t.apply(None);
    assert!(t.adaptive_spin.load(Ordering::Relaxed));
    // leave the process-wide tuning as the C++ default for the other tests
    t.apply(Some("spin=60,dry=4,adaptive=1,wait=1,waitspin=30"));
}

// ---------------------------------------------------------------- WarpEngines (tests/Warp190ikTests.inc, the
// parts that are the engine's own: the FFT, resampling, grains and the pitch detector)

fn sine(hz: f64, seconds: f64, rate: f64, level: f64) -> Vec<f32> {
    (0..(seconds * rate) as i64)
        .map(|i| (level * (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin()) as f32)
        .collect()
}

#[test]
fn fft_round_trip_is_scaled_by_the_size() {
    use crate::fft::{C, RealFft};
    let n = 256;
    let frame: Vec<f32> = (0..n).map(|i| (i as f32 * 0.1).sin()).collect();
    let fft = RealFft::new(n);
    let mut spectra = vec![C::default(); n / 2];
    fft.fft(&frame, &mut spectra);
    let mut back = vec![0.0f32; n];
    fft.ifft(&spectra, &mut back);
    for i in 0..n {
        assert!((back[i] - frame[i] * n as f32).abs() < 1e-2, "at {i}: {} vs {}", back[i], frame[i] * n as f32);
    }
}

#[test]
fn warp_resample_keeps_the_length_and_the_tone() {
    use crate::warp_engines::resample_to;
    let input = vec![sine(440.0, 0.25, 44100.0, 0.5)];
    let out = resample_to(&input, 11025);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].len(), 11025);
    // zero crossings: the tone survives at the new rate (22050 -> 440 Hz is 220 crossings/s)
    let x = &out[0];
    let mut crossings = 0;
    for i in 1..x.len() {
        if x[i - 1] < 0.0 && x[i] >= 0.0 {
            crossings += 1;
        }
    }
    let hz = crossings as f64 / (x.len() as f64 / 44100.0);
    assert!((hz - 440.0).abs() < 10.0, "got {hz}");
}

#[test]
fn warp_texture_at_source_speed_reconstructs_the_tone() {
    use crate::warp_engines::texture;
    let rate = 44100.0;
    let input = vec![sine(440.0, 0.5, rate, 0.5)];
    let out = texture(&input, input[0].len() as i64, rate, &|t| t, 65.0, 0.0, 1, 1.0);
    assert_eq!(out[0].len(), input[0].len());
    // the two overlapping sine windows keep the power: the level is the source's times 1…sqrt(2)
    let rms = |x: &[f32]| (x.iter().map(|&v| v * v as f32).sum::<f32>() / x.len() as f32).sqrt();
    let ratio = rms(&out[0]) / rms(&input[0]);
    assert!(ratio > 0.9 && ratio < 1.6, "ratio {ratio}");
    // a fixed seed repeats
    let again = texture(&input, input[0].len() as i64, rate, &|t| t, 65.0, 25.0, 7, 1.0);
    let same = texture(&input, input[0].len() as i64, rate, &|t| t, 65.0, 25.0, 7, 1.0);
    assert_eq!(again, same);
}

#[test]
fn warp_pitch_track_finds_a_tone() {
    use crate::warp_engines::pitch_track;
    let rate = 44100.0;
    let x = sine(440.0, 0.5, rate, 0.5);
    let track = pitch_track(&x, x.len() as i64, rate);
    assert_eq!(track.hop, (rate * 0.005).round() as i64);
    let voiced: Vec<f32> = track.semitones.iter().copied().filter(|v| !v.is_nan()).collect();
    assert!(!voiced.is_empty());
    let middle = &voiced[voiced.len() / 4..3 * voiced.len() / 4];
    let mean = middle.iter().sum::<f32>() / middle.len() as f32;
    assert!((mean - 69.0).abs() < 0.5, "A4 = 69 semitones, got {mean}");
}

#[test]
fn warp_pitch_aware_cuts_finds_a_legato_step() {
    use crate::warp_engines::pitch_aware_cuts;
    let rate = 44100.0;
    let mut x = sine(220.0, 0.5, rate, 0.4);
    x.extend(sine(330.0, 0.5, rate, 0.4));
    let cuts = pitch_aware_cuts(&x, x.len() as i64, rate, &[]);
    let boundary = (0.5 * rate) as i64;
    assert!(cuts.iter().any(|&c| (c - boundary).abs() < 3000), "cuts {cuts:?} around {boundary}");
    assert!(cuts.iter().all(|&c| c > 0 && c < x.len() as i64));
}

#[test]
fn warp_formant_lifter_follows_the_envelope_setting() {
    use crate::warp_engines::formant_lifter;
    assert_eq!(formant_lifter(128.0, 44100.0), 32);
    assert_eq!(formant_lifter(8.0, 44100.0), 2); // (the 2-sample floor)
    assert_eq!(formant_lifter(256.0, 44100.0), 64);
    assert_eq!(formant_lifter(128.0, 88200.0), 64);
    assert_eq!(formant_lifter(1.0, 44100.0), 2); // clamped to 8 first
}

// ---------------------------------------------------------------- LiveEventQueue (core/LiveEventQueue.h)

#[test]
fn spsc_queue_fifo_full_and_wraparound() {
    use crate::live_event_queue::SpscQueue;
    let q: SpscQueue<i32, 4> = SpscQueue::new();
    assert_eq!(q.pop(), None);
    assert!(q.push(1) && q.push(2) && q.push(3));
    assert!(!q.push(4)); // (one slot kept free: full)
    assert_eq!(q.pop(), Some(1));
    assert!(q.push(4));
    assert_eq!((q.pop(), q.pop(), q.pop()), (Some(2), Some(3), Some(4)));
    assert_eq!(q.pop(), None);
    // wrap the indices several times
    for round in 0..10 {
        assert!(q.push(round));
        assert_eq!(q.pop(), Some(round));
    }
}

#[test]
fn spsc_queue_producer_and_consumer_threads() {
    use crate::live_event_queue::SpscQueue;
    use std::sync::Arc;
    let q: Arc<SpscQueue<u32, 64>> = Arc::new(SpscQueue::new());
    let producer = {
        let q = q.clone();
        std::thread::spawn(move || {
            for i in 0..1000u32 {
                while !q.push(i) {
                    std::hint::spin_loop();
                }
            }
        })
    };
    let consumer = {
        let q = q.clone();
        std::thread::spawn(move || {
            let mut got = Vec::new();
            while got.len() < 1000 {
                if let Some(v) = q.pop() {
                    got.push(v);
                } else {
                    std::hint::spin_loop();
                }
            }
            got
        })
    };
    producer.join().unwrap();
    let got = consumer.join().unwrap();
    assert_eq!(got, (0..1000u32).collect::<Vec<_>>());
}

// ---------------------------------------------------------------- AudioEdit (tests/AudioEditTests.inc)

mod audio_edit_tests {
    use crate::audio_edit as ae;

    /// Stereo ramp: left[i] = i, right[i] = -i.
    fn ramp_doc(frames: i64, rate: f64) -> ae::Document {
        let mut d = ae::Document::new();
        d.audio.sample_rate = rate;
        d.audio.channels = vec![
            (0..frames).map(|i| i as f32).collect(),
            (0..frames).map(|i| -(i as f32)).collect(),
        ];
        d
    }

    fn sine_doc(freq: f64, seconds: f64, rate: f64, amplitude: f32, channels: i32) -> ae::Document {
        let mut d = ae::Document::new();
        d.audio.sample_rate = rate;
        let n = (seconds * rate).round() as usize;
        d.audio.channels = (0..channels as usize)
            .map(|_| {
                (0..n)
                    .map(|i| amplitude * (2.0 * std::f64::consts::PI * freq * i as f64 / rate).sin() as f32)
                    .collect()
            })
            .collect();
        d
    }

    /// Dominant frequency by zero crossings of channel 0 over [from, to).
    fn zero_cross_freq(a: &ae::Audio, from: i64, to: i64) -> f64 {
        let mut crossings = 0;
        let x = &a.channels[0];
        for i in from + 1..to {
            if (x[i as usize - 1] < 0.0) != (x[i as usize] < 0.0) {
                crossings += 1;
            }
        }
        crossings as f64 * 0.5 / ((to - from) as f64 / a.sample_rate)
    }

    #[test]
    fn copy_cut_erase_insert() {
        let mut d = ramp_doc(100, 1000.0);
        let c = ae::copy(&d.audio, ae::Range::new(10, 20));
        assert_eq!(c.frames(), 10);
        assert_eq!(c.num_channels(), 2);
        assert_eq!(c.channels[0][0], 10.0);
        assert_eq!(c.channels[1][9], -19.0);

        let mut cut_doc = d.clone();
        let clip = ae::cut(&mut cut_doc, ae::Range::new(10, 20));
        assert_eq!(clip.frames(), 10);
        assert_eq!(clip.channels[0][3], 13.0);
        assert_eq!(cut_doc.audio.frames(), 90);
        assert_eq!(cut_doc.audio.channels[0][10], 20.0);
        assert_eq!(cut_doc.audio.channels[1][9], -9.0);

        let mut erased = d.clone();
        ae::erase(&mut erased, ae::Range::new(0, 50));
        assert_eq!(erased.audio.frames(), 50);
        assert_eq!(erased.audio.channels[0][0], 50.0);
        ae::erase(&mut erased, ae::Range::new(40, 40));
        assert_eq!(erased.audio.frames(), 50);
        ae::erase(&mut erased, ae::Range::new(45, 999));
        assert_eq!(erased.audio.frames(), 45);

        ae::insert(&mut cut_doc, 10, &clip);
        assert_eq!(cut_doc.audio.frames(), 100);
        for i in 0..100 {
            assert_eq!(cut_doc.audio.channels[0][i], i as f32);
            assert_eq!(cut_doc.audio.channels[1][i], -(i as f32));
        }

        let mut empty = ae::Document::new();
        ae::insert(&mut empty, 0, &clip);
        assert_eq!(empty.audio.frames(), 10);
        assert_eq!(empty.audio.sample_rate, 1000.0);
    }

    #[test]
    fn paste_replace_mix_conform() {
        let d = ramp_doc(100, 1000.0);
        let mono = ae::Audio {
            channels: vec![vec![1.0; 5]],
            sample_rate: 1000.0,
        };
        let mut r = d.clone();
        ae::paste_replace(&mut r, ae::Range::new(10, 30), &mono);
        assert_eq!(r.audio.frames(), 85);
        assert_eq!(r.audio.channels[0][10], 1.0);
        assert_eq!(r.audio.channels[1][14], 1.0);
        assert_eq!(r.audio.channels[0][15], 30.0);

        let mut m = d.clone();
        ae::paste_mix(&mut m, 98, &mono);
        assert_eq!(m.audio.frames(), 103);
        assert_eq!(m.audio.channels[0][98], 99.0);
        assert_eq!(m.audio.channels[1][99], -98.0);
        assert_eq!(m.audio.channels[0][102], 1.0);

        let stereo = ae::Audio {
            channels: vec![vec![0.8; 200], vec![0.2; 200]],
            sample_rate: 2000.0,
        };
        let c = ae::conform(&stereo, 1, 1000.0);
        assert_eq!(c.num_channels(), 1);
        assert_eq!(c.frames(), 100);
        assert_eq!(c.sample_rate, 1000.0);
        assert!((c.channels[0][50] - 0.5).abs() < 1.0e-4);
        assert!((c.channels[0][0] - 0.5).abs() < 1.0e-3);
    }

    #[test]
    fn trim_clear_silence_after_loop() {
        let mut d = ramp_doc(100, 1000.0);
        ae::trim(&mut d, ae::Range::new(20, 30));
        assert_eq!(d.audio.frames(), 10);
        assert_eq!(d.audio.channels[0][0], 20.0);
        assert_eq!(d.audio.channels[0][9], 29.0);

        let mut c = ramp_doc(100, 1000.0);
        ae::clear(&mut c, ae::Range::new(10, 20));
        assert_eq!(c.audio.frames(), 100);
        assert_eq!(c.audio.channels[0][10], 0.0);
        assert_eq!(c.audio.channels[1][19], 0.0);
        assert_eq!(c.audio.channels[0][20], 20.0);

        let mut s = ramp_doc(100, 1000.0);
        ae::insert_silence(&mut s, 50, 25);
        assert_eq!(s.audio.frames(), 125);
        assert_eq!(s.audio.channels[0][50], 0.0);
        assert_eq!(s.audio.channels[0][74], 0.0);
        assert_eq!(s.audio.channels[0][75], 50.0);

        let mut l = ramp_doc(100, 1000.0);
        ae::set_loop(&mut l, ae::Range::new(10, 60));
        ae::delete_after_loop(&mut l);
        assert_eq!(l.audio.frames(), 60);
        assert_eq!(l.loop_start, 10);
        assert_eq!(l.loop_end, 60);
    }

    #[test]
    fn fades_and_curves() {
        for c in [ae::Curve::Linear, ae::Curve::Smooth, ae::Curve::Exponential, ae::Curve::Logarithmic] {
            assert_eq!(ae::curve_gain(c, 0.0), 0.0);
            assert!((ae::curve_gain(c, 1.0) - 1.0).abs() < 1.0e-6);
            let mut prev = -1.0f32;
            let mut rising = true;
            for i in 0..=20 {
                let g = ae::curve_gain(c, i as f32 / 20.0);
                rising = rising && g >= prev;
                prev = g;
            }
            assert!(rising);
        }
        assert!(ae::curve_gain(ae::Curve::Exponential, 0.5) < 0.5);
        assert!(ae::curve_gain(ae::Curve::Logarithmic, 0.5) > 0.5);
        assert!((ae::curve_gain(ae::Curve::Smooth, 0.5) - 0.5).abs() < 1.0e-6);

        let mut d = ae::Document::new();
        d.audio.sample_rate = 1000.0;
        d.audio.channels = vec![vec![1.0; 100]];
        let mut in_ = d.clone();
        ae::fade_in(&mut in_, ae::Range::new(0, 11), ae::Curve::Linear);
        assert_eq!(in_.audio.channels[0][0], 0.0);
        assert!((in_.audio.channels[0][5] - 0.5).abs() < 1.0e-6);
        assert_eq!(in_.audio.channels[0][10], 1.0);
        assert_eq!(in_.audio.channels[0][50], 1.0);
        let mut out = d.clone();
        ae::fade_out(&mut out, ae::Range::new(89, 100), ae::Curve::Smooth);
        assert_eq!(out.audio.channels[0][88], 1.0);
        assert_eq!(out.audio.channels[0][89], 1.0);
        assert_eq!(out.audio.channels[0][99], 0.0);

        let mut k = ae::Document::new();
        k.audio.sample_rate = 10000.0;
        k.audio.channels = vec![vec![1.0; 1000]];
        ae::declick_in(&mut k, ae::Range::default());
        ae::declick_out(&mut k, ae::Range::default());
        assert_eq!(k.audio.channels[0][0], 0.0);
        assert_eq!(k.audio.channels[0][40], 1.0);
        assert_eq!(k.audio.channels[0][999], 0.0);
        assert_eq!(k.audio.channels[0][959], 1.0);
    }

    #[test]
    fn gain_normalize_polarity_dc() {
        let mut d = sine_doc(100.0, 0.1, 8000.0, 0.25, 2);
        let g = ae::normalize(&mut d, ae::Range::default(), 0.0);
        assert!((g - 4.0).abs() < 0.01, "gain {g}");
        assert!((ae::peak(&d.audio, ae::Range::new(0, d.audio.frames())) - 1.0).abs() < 1.0e-5);
        ae::normalize(&mut d, ae::Range::default(), -6.0);
        assert!((ae::peak(&d.audio, ae::Range::new(0, d.audio.frames())) - 0.501187).abs() < 1.0e-4);

        let mut s = ae::Document::new();
        s.audio = ae::silence(2, 44100.0, 100);
        assert_eq!(ae::normalize(&mut s, ae::Range::default(), 0.0), 1.0);

        let mut p = ramp_doc(10, 1000.0);
        ae::amp(&mut p, ae::Range::default(), 0.5, 0.5);
        assert!((p.audio.channels[0][4] - 4.0 * 0.25).abs() < 1.0e-6);
        assert!((p.audio.channels[1][4] + 4.0 * 0.5).abs() < 1.0e-6);

        let mut inv = ramp_doc(10, 1000.0);
        ae::invert(&mut inv, ae::Range::new(2, 4));
        assert_eq!(inv.audio.channels[0][2], -2.0);
        assert_eq!(inv.audio.channels[1][3], 3.0);
        assert_eq!(inv.audio.channels[0][4], 4.0);

        let mut dc = sine_doc(50.0, 0.2, 1000.0, 0.5, 1);
        for v in &mut dc.audio.channels[0] {
            *v += 0.3;
        }
        ae::remove_dc(&mut dc, ae::Range::default());
        let mean: f64 = dc.audio.channels[0].iter().map(|&v| v as f64).sum::<f64>() / dc.audio.frames() as f64;
        assert!(mean.abs() < 1.0e-5);
        let r = ae::rms(&dc.audio, ae::Range::new(0, dc.audio.frames()));
        assert!(r > 0.34 && r < 0.36);
    }

    #[test]
    fn reverse_channels() {
        let mut d = ramp_doc(10, 1000.0);
        ae::add_marker(&mut d, 2, "a");
        ae::add_region(&mut d, ae::Range::new(1, 3), "r");
        ae::reverse(&mut d, ae::Range::new(0, 10));
        assert_eq!(d.audio.channels[0][0], 9.0);
        assert_eq!(d.audio.channels[1][9], 0.0);
        assert_eq!(d.markers.len(), 2);
        assert_eq!(d.markers[0].start, 7);
        assert_eq!(d.markers[0].end, 9);
        assert_eq!(d.markers[1].start, 8);
        assert_eq!(d.markers[1].name, "a");

        let mut s = ramp_doc(4, 1000.0);
        ae::swap_channels(&mut s);
        assert_eq!(s.audio.channels[0][3], -3.0);
        assert_eq!(s.audio.channels[1][3], 3.0);
        let mut m = ramp_doc(4, 1000.0);
        ae::to_mono(&mut m, ae::MonoSource::Merged);
        assert_eq!(m.audio.num_channels(), 1);
        assert_eq!(m.audio.channels[0][3], 0.0);
        let mut r = ramp_doc(4, 1000.0);
        ae::to_mono(&mut r, ae::MonoSource::Right);
        assert_eq!(r.audio.channels[0][2], -2.0);
        ae::to_stereo(&mut r);
        assert_eq!(r.audio.num_channels(), 2);
        assert_eq!(r.audio.channels[1][2], -2.0);
    }

    #[test]
    fn resample_speed_stretch_pitch() {
        let mut d = sine_doc(440.0, 0.5, 44100.0, 0.5, 2);
        ae::resample(&mut d, 22050.0);
        assert_eq!(d.audio.sample_rate, 22050.0);
        assert_eq!(d.audio.frames(), 11025);
        assert!((zero_cross_freq(&d.audio, 1000, 10000) - 440.0).abs() < 3.0);
        assert!((ae::peak(&d.audio, ae::Range::new(1000, 10000)) - 0.5).abs() < 0.01);

        let mut hi = sine_doc(15000.0, 0.2, 44100.0, 0.5, 2);
        ae::resample(&mut hi, 22050.0);
        assert!(ae::rms(&hi.audio, ae::Range::new(500, hi.audio.frames() - 500)) < 0.01);

        let dc = vec![0.7f32; 100];
        let up = ae::resample_channel(&dc, 333);
        assert!(up.iter().all(|&v| (v - 0.7).abs() < 1.0e-4));
        assert_eq!(up.len(), 333);

        let mut s = sine_doc(440.0, 0.5, 44100.0, 0.5, 2);
        ae::change_speed(&mut s, ae::Range::default(), 0.5);
        assert_eq!(s.audio.frames(), 11025);
        assert!((zero_cross_freq(&s.audio, 500, 10500) - 880.0).abs() < 6.0);

        let mut t = sine_doc(440.0, 0.5, 44100.0, 0.5, 2);
        ae::add_marker(&mut t, 11025, "mid");
        ae::add_marker(&mut t, 22000, "end");
        ae::time_stretch(&mut t, ae::Range::new(0, 11025), 2.0);
        assert_eq!(t.audio.frames(), 22050 + 11025);
        assert!((zero_cross_freq(&t.audio, 2000, 20000) - 440.0).abs() < 6.0, "stretch pitch {}", zero_cross_freq(&t.audio, 2000, 20000));
        assert_eq!(t.markers.len(), 2);
        assert_eq!(t.markers[0].start, 22050);
        assert_eq!(t.markers[1].start, 22000 + 11025);

        let mut p = sine_doc(440.0, 0.5, 44100.0, 0.5, 2);
        ae::pitch_shift(&mut p, ae::Range::default(), 12.0);
        assert_eq!(p.audio.frames(), 22050);
        assert!((zero_cross_freq(&p.audio, 3000, 19000) - 880.0).abs() < 12.0, "shift pitch {}", zero_cross_freq(&p.audio, 3000, 19000));
    }

    #[test]
    fn markers_follow_edits() {
        let mut d = ramp_doc(100, 1000.0);
        ae::add_marker(&mut d, 10, "a");
        ae::add_marker(&mut d, 50, "b");
        ae::add_region(&mut d, ae::Range::new(60, 80), "r");
        ae::set_loop(&mut d, ae::Range::new(40, 90));
        assert_eq!(d.markers.len(), 3);
        assert!(d.markers[2].is_region());

        let mut e = d.clone();
        ae::erase(&mut e, ae::Range::new(45, 70));
        assert_eq!(e.markers.len(), 2);
        assert_eq!(e.markers[1].start, 45);
        assert_eq!(e.markers[1].end, 55);
        assert_eq!(e.loop_start, 40);
        assert_eq!(e.loop_end, 65);

        let mut i = d.clone();
        ae::insert_silence(&mut i, 20, 5);
        assert_eq!(i.markers[0].start, 10);
        assert_eq!(i.markers[1].start, 55);
        assert_eq!(i.markers[2].start, 65);
        assert_eq!(i.loop_end, 95);

        let mut t = d.clone();
        ae::trim(&mut t, ae::Range::new(50, 100));
        assert_eq!(t.markers.len(), 2);
        assert_eq!(t.markers[0].start, 0);
        assert_eq!(t.markers[1].start, 10);
        assert_eq!(t.loop_start, 0);
        assert_eq!(t.loop_end, 40);

        let mut l = d.clone();
        ae::erase(&mut l, ae::Range::new(30, 95));
        assert!(!l.has_loop());

        let mut r = d.clone();
        assert_eq!(ae::remove_markers(&mut r, ae::Range::new(0, 61)), 3);
        let mut r2 = d.clone();
        assert_eq!(ae::remove_markers(&mut r2, ae::Range::new(50, 50)), 1);
        assert_eq!(r2.markers.len(), 2);

        let mut s = ramp_doc(100, 1000.0);
        ae::add_marker(&mut s, 50, "");
        ae::set_loop(&mut s, ae::Range::new(10, 20));
        ae::resample(&mut s, 2000.0);
        assert_eq!(s.markers[0].start, 100);
        assert_eq!(s.loop_start, 20);
        assert_eq!(s.loop_end, 40);
        ae::set_loop(&mut s, ae::Range::default());
        assert!(!s.has_loop());
    }

    #[test]
    fn zero_crossing_and_onsets() {
        let d = sine_doc(100.0, 0.1, 1000.0, 0.5, 1);
        let z = ae::nearest_zero_crossing(&d.audio, 12, 10);
        assert!(z == 10 || z == 11, "z {z}");
        assert_eq!(ae::nearest_zero_crossing(&d.audio, 12, 0), 12);

        let mut c = ae::Document::new();
        c.audio = ae::silence(1, 44100.0, 44100);
        let mut seed = 1u32;
        for v in &mut c.audio.channels[0] {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *v = ((seed >> 8) as f32 / 16777216.0 - 0.5) * 0.001;
        }
        for at in [4410i64, 15000, 30000] {
            for i in 0..2000 {
                c.audio.channels[0][(at + i) as usize] +=
                    0.8 * (-(i as f32) / 300.0).exp() * (0.3 * i as f32).sin();
            }
        }
        let onsets = ae::detect_onsets(&c.audio, 0.5);
        assert_eq!(onsets.len(), 3, "onsets {onsets:?}");
        assert!((onsets[0] - 4410).abs() < 300);
        assert!((onsets[1] - 15000).abs() < 300);
        assert!((onsets[2] - 30000).abs() < 300);
    }

    #[test]
    fn history_undo_redo() {
        let mut h = ae::History::new(1usize << 30);
        let mut d = ramp_doc(100, 1000.0);
        h.reset(&d, "Open");
        assert!(!h.can_undo() && !h.can_redo() && h.size() == 1);

        ae::erase(&mut d, ae::Range::new(0, 10));
        h.commit(&d, "Delete");
        ae::reverse(&mut d, ae::Range::default());
        h.commit(&d, "Reverse");
        assert_eq!(h.size(), 3);
        assert_eq!(h.get_position(), 2);
        assert_eq!(h.label(1), "Delete");

        assert_eq!(h.undo().audio.frames(), 90);
        assert_eq!(h.current().audio.channels[0][0], 10.0);
        assert_eq!(h.undo().audio.frames(), 100);
        assert!(!h.can_undo() && h.can_redo());
        assert_eq!(h.redo().audio.frames(), 90);
        assert_eq!(h.jump_to(2).audio.channels[0][0], 99.0);

        h.jump_to(0);
        let mut e = h.current().clone();
        ae::clear(&mut e, ae::Range::default());
        h.commit(&e, "Clear");
        assert_eq!(h.size(), 2);
        assert!(!h.can_redo());
        assert_eq!(h.label(1), "Clear");

        let mut small = ae::History::new(1000);
        let s = ramp_doc(100, 1000.0); // 800 bytes per state
        small.reset(&s, "Open");
        small.commit(&s, "a");
        small.commit(&s, "b");
        assert_eq!(small.size(), 2);
        assert_eq!(small.label(0), "a");
        assert!(small.can_undo());
    }

    #[test]
    fn spectrogram_of_a_tone() {
        let d = sine_doc(1000.0, 0.5, 44100.0, 1.0, 2);
        let s = ae::spectrogram(&d.audio, ae::Range::new(0, d.audio.frames()), 8, 2048);
        assert_eq!(s.columns, 8);
        assert_eq!(s.bins, 1024);
        let mut best = 0;
        for b in 1..s.bins {
            if s.at(4, b) > s.at(4, best) {
                best = b;
            }
        }
        let hz = best as f64 * 44100.0 / 2048.0;
        assert!((hz - 1000.0).abs() < 25.0, "peak {hz}");
        assert!(s.at(4, best) > -3.0 && s.at(4, best) < 0.5, "level {}", s.at(4, best));
        assert!(s.at(4, 600) < -60.0);
        assert_eq!(ae::spectrogram(&d.audio, ae::Range::new(0, 100), 4, 1000).columns, 0);
    }

    #[test]
    fn wav_roundtrip_with_markers() {
        let mut d = sine_doc(440.0, 0.05, 48000.0, 0.5, 2);
        ae::add_marker(&mut d, 100, "kick");
        ae::add_region(&mut d, ae::Range::new(500, 900), "snare");
        ae::add_marker(&mut d, 1200, "");
        ae::set_loop(&mut d, ae::Range::new(200, 2000));

        for format in [ae::WavFormat::Int16, ae::WavFormat::Int24, ae::WavFormat::Float32] {
            let bytes = ae::encode_wav(&d, format);
            let mut back = ae::Document::new();
            assert!(ae::decode_wav(&bytes, &mut back));
            assert_eq!(back.audio.sample_rate, 48000.0);
            assert_eq!(back.audio.num_channels(), 2);
            assert_eq!(back.audio.frames(), d.audio.frames());
            let tolerance = match format {
                ae::WavFormat::Int16 => 1.0e-4,
                ae::WavFormat::Int24 => 1.0e-6,
                ae::WavFormat::Float32 => 0.0,
            };
            let mut err = 0.0f32;
            for i in 0..d.audio.frames() as usize {
                err = err.max((back.audio.channels[1][i] - d.audio.channels[1][i]).abs());
            }
            assert!(err <= tolerance, "err {err} for {format:?}");
            assert_eq!(back.markers.len(), 3);
            assert_eq!(back.markers[0].start, 100);
            assert_eq!(back.markers[0].name, "kick");
            assert!(!back.markers[0].is_region());
            assert_eq!(back.markers[1].start, 500);
            assert_eq!(back.markers[1].end, 900);
            assert_eq!(back.markers[1].name, "snare");
            assert_eq!(back.markers[2].start, 1200);
            assert!(back.markers[2].name.is_empty());
            assert_eq!(back.loop_start, 200);
            assert_eq!(back.loop_end, 2000);
            let riff = bytes[4] as usize | (bytes[5] as usize) << 8 | (bytes[6] as usize) << 16 | (bytes[7] as usize) << 24;
            assert_eq!(riff, bytes.len() - 8);
        }

        let bytes = ae::encode_wav(&d, ae::WavFormat::Int16);
        let mut only = ae::Document::new();
        only.audio = ae::silence(2, 48000.0, d.audio.frames());
        assert!(ae::decode_wav_markers(&bytes, &mut only));
        assert_eq!(only.markers.len(), 3);
        assert_eq!(only.loop_end, 2000);

        let mut mono = ae::Document::new();
        mono.audio = ae::silence(1, 22050.0, 10);
        let m = ae::encode_wav(&mono, ae::WavFormat::Int24);
        let mut mb = ae::Document::new();
        assert!(ae::decode_wav(&m, &mut mb));
        assert_eq!(mb.audio.num_channels(), 1);
        assert!(mb.markers.is_empty());
        assert!(!mb.has_loop());
        let junk = [b'R', b'I', b'F', b'X'];
        assert!(!ae::decode_wav(&junk, &mut mb));
    }

    #[test]
    fn wav_extras_markers_and_acid() {
        let mut d = sine_doc(440.0, 0.05, 44100.0, 0.5, 2);
        ae::add_region(&mut d, ae::Range::new(1500, 1900), "b");
        ae::add_marker(&mut d, 300, "a");
        ae::add_marker(&mut d, 2000, "");
        let mut bytes = ae::encode_wav(&d, ae::WavFormat::Int16);
        let acid: [u8; 32] = [
            b'a', b'c', b'i', b'd', 24, 0, 0, 0, 2, 0, 0, 0, 60, 0, 0, 0x80, 0, 0, 0, 0, 8, 0, 0, 0, 4, 0, 4, 0, 0, 0, 0xf0, 0x42,
        ];
        bytes.extend_from_slice(&acid);
        let riff = (bytes.len() - 8) as u32;
        for k in 0..4 {
            bytes[4 + k] = (riff >> (8 * k)) as u8;
        }
        let x = ae::decode_wav_extras(&bytes, bytes.len(), d.audio.frames());
        assert_eq!(x.marker_starts, vec![300, 1500, 2000]);
        assert_eq!(x.acid_beats, 8.0);
        let clamped = ae::decode_wav_extras(&bytes, bytes.len(), 1000);
        assert_eq!(clamped.marker_starts, vec![300, 999, 999]);
        let mut plain = sine_doc(440.0, 0.01, 44100.0, 0.5, 2);
        let p = ae::encode_wav(&plain, ae::WavFormat::Int24);
        let none = ae::decode_wav_extras(&p, p.len(), plain.audio.frames());
        assert!(none.marker_starts.is_empty());
        assert_eq!(none.acid_beats, 0.0);
        let junk = [b'R', b'I', b'F', b'X'];
        assert!(ae::decode_wav_extras(&junk, junk.len(), 10).marker_starts.is_empty());
        let _ = &mut plain;
    }

    #[test]
    fn envelopes_and_sample_props() {
        let e = ae::Envelope::flat(0.5);
        assert_eq!(e.at(0.0), 0.5);
        assert_eq!(e.at(0.75), 0.5);
        let mut e = ae::Envelope::default();
        assert_eq!(e.at(0.3), 0.0);
        e.insert(0.5, 1.0, 0.0);
        e.insert(0.0, 0.0, 0.0);
        e.insert(1.0, 0.0, 0.0);
        assert!((e.at(0.5) - 1.0).abs() < 1e-9);
        assert!((e.at(0.25) - 0.5).abs() < 1e-9);
    }
}

// ---------------------------------------------------------------- AudioEditTools (tests/AudioEditToolsTests.inc)

mod audio_edit_tools_tests {
    use crate::audio_edit as ae;
    use crate::audio_edit_tools as at;
    use crate::audio_edit::EnvPoint;

    fn rms_of(v: &[f32], a: i64, b: i64) -> f64 {
        let mut e = 0.0;
        for i in a..b {
            e += v[i as usize] as f64 * v[i as usize] as f64;
        }
        if b > a { (e / (b - a) as f64).sqrt() } else { 0.0 }
    }

    /// The level of a sine at `hz` in x (a single-bin DFT over [a, b)).
    fn tone_level(x: &[f32], a: i64, b: i64, hz: f64, sr: f64) -> f64 {
        let mut re = 0.0;
        let mut im = 0.0;
        for i in a..b {
            let ph = 2.0 * std::f64::consts::PI * hz * i as f64 / sr;
            re += x[i as usize] as f64 * ph.cos();
            im += x[i as usize] as f64 * ph.sin();
        }
        2.0 * re.hypot(im) / (b - a) as f64
    }

    fn sine_doc(freq: f64, seconds: f64, rate: f64, amplitude: f32) -> ae::Document {
        let mut d = ae::Document::new();
        d.audio.sample_rate = rate;
        let n = (seconds * rate).round() as usize;
        d.audio.channels = (0..2)
            .map(|_| {
                (0..n)
                    .map(|i| amplitude * (2.0 * std::f64::consts::PI * freq * i as f64 / rate).sin() as f32)
                    .collect()
            })
            .collect();
        d
    }

    fn ramp_doc(frames: i64) -> ae::Document {
        let mut d = ae::Document::new();
        d.audio.sample_rate = 1000.0;
        d.audio.channels = vec![
            (0..frames).map(|i| i as f32).collect(),
            (0..frames).map(|i| -(i as f32)).collect(),
        ];
        d
    }

    fn noise_doc(seconds: f64, level: f32, rate: f64, seed: u32) -> ae::Document {
        let mut d = ae::Document::new();
        d.audio = ae::silence(2, rate, (seconds * rate) as i64);
        at::generate_noise(&mut d, ae::Range::default(), level, seed, 0);
        d
    }

    #[test]
    fn envelope_eval_and_point_tools() {
        let mut e = ae::Envelope {
            points: vec![
                EnvPoint { x: 0.0, y: 0.0, tension: 0.0 },
                EnvPoint { x: 0.5, y: 1.0, tension: 0.0 },
                EnvPoint { x: 1.0, y: 0.0, tension: 0.0 },
            ],
        };
        assert!((e.at(0.25) - 0.5).abs() < 1e-9);
        assert!((e.at(0.75) - 0.5).abs() < 1e-9);
        e.points[1].tension = 0.5; // slow start on the rising segment
        assert!(e.at(0.25) < 0.5);

        let mut f = ae::Envelope::flat(0.5);
        at::scale_levels(&mut f, 0.0, 2.0, 0.0, 0.0);
        assert!((f.points[0].y - 1.0).abs() < 1e-9);
        at::scale_levels(&mut f, 0.0, 1.0, -0.25, 0.0);
        assert!((f.points[0].y - 0.75).abs() < 1e-9);
        at::flip_levels(&mut f);
        assert!((f.points[0].y - 0.25).abs() < 1e-9);

        let mut g = ae::Envelope {
            points: vec![
                EnvPoint { x: 0.0, y: 0.2, tension: 0.0 },
                EnvPoint { x: 0.5, y: 0.4, tension: 0.0 },
                EnvPoint { x: 1.0, y: 0.6, tension: 0.0 },
            ],
        };
        at::normalize_levels(&mut g);
        assert!(g.points[0].y.abs() < 1e-9);
        assert!((g.points[2].y - 1.0).abs() < 1e-9);

        let mut h = ae::Envelope {
            points: vec![
                EnvPoint { x: 0.0, y: 0.0, tension: 0.0 },
                EnvPoint { x: 0.25, y: 0.25, tension: 0.0 },
                EnvPoint { x: 0.5, y: 0.5, tension: 0.0 },
                EnvPoint { x: 0.75, y: 0.0, tension: 0.0 },
                EnvPoint { x: 1.0, y: 0.0, tension: 0.0 },
            ],
        };
        at::decimate_points(&mut h, 0.5);
        assert_eq!(h.points.len(), 4);
        assert!((h.points[1].x - 0.5).abs() < 1e-9);
        at::decimate_points(&mut h, 0.0);
        assert_eq!(h.points.len(), 4);
    }

    #[test]
    fn smooth_filter_sequence() {
        let step = ae::Envelope {
            points: vec![
                EnvPoint { x: 0.0, y: 0.0, tension: 0.0 },
                EnvPoint { x: 0.5, y: 0.0, tension: 0.0 },
                EnvPoint { x: 0.5, y: 1.0, tension: 0.0 },
                EnvPoint { x: 1.0, y: 1.0, tension: 0.0 },
            ],
        };
        let mut s = step.clone();
        at::smooth_up(&mut s, 0.5, 0.5, 0.5, 0.5, 0.0, 0.2);
        assert!(s.at(0.52) < 0.5);
        assert!(s.at(0.99) > 0.9);
        assert!(s.at(0.4) < 0.01);

        let mut f = step.clone();
        at::filter_envelope(&mut f, &ae::Envelope::default(), 0.3, 0.0, 0.1);
        assert!(f.at(0.45) > 0.02 && f.at(0.55) < 0.98);
        assert!(f.at(0.05) < 0.01 && f.at(0.95) > 0.99);

        let mut q = at::SequenceSettings::new();
        q.levels = vec![1.0, 0.5];
        q.breaks = vec![false, true];
        q.steps_per_unit = 2;
        let seq = at::create_sequence(&q, 2.0); // 4 steps of 1/4
        assert!(seq.at(0.125 * 0.3) > 0.5);
        assert!(seq.at(0.25 + 0.05) < 1e-6);
        assert!(seq.at(0.5 + 0.05) > 0.5);
    }

    #[test]
    fn amp_mixdown_and_levels() {
        let mut d = sine_doc(440.0, 0.2, 44100.0, 0.5);
        let n = d.audio.frames();
        let a = at::AmpSettings { pan: 1.0, ..Default::default() };
        at::amp_tool(&mut d, ae::Range::default(), &a);
        assert!(rms_of(&d.audio.channels[0], 0, n) < 1e-6);
        assert!((rms_of(&d.audio.channels[1], 0, n) - 0.5 / 2.0f64.sqrt()).abs() < 1e-3);

        let mut e = sine_doc(440.0, 0.2, 44100.0, 0.5);
        let b = at::AmpSettings { pan: 0.5, circular_law: true, ..Default::default() };
        at::amp_tool(&mut e, ae::Range::default(), &b);
        let l = rms_of(&e.audio.channels[0], 0, n);
        let r = rms_of(&e.audio.channels[1], 0, n);
        assert!(r > l && r <= 0.5 / 2.0f64.sqrt() + 1e-6);

        let mut m = ramp_doc(100);
        let c = at::AmpSettings { stereo_separation: -1.0, ..Default::default() };
        at::amp_tool(&mut m, ae::Range::default(), &c);
        assert!(m.audio.channels[0][50].abs() < 1e-6);
        assert!(m.audio.channels[1][50].abs() < 1e-6);

        let mut v = sine_doc(100.0, 0.5, 44100.0, 0.5);
        let vol = ae::Envelope {
            points: vec![
                EnvPoint { x: 0.0, y: 0.5, tension: 0.0 },
                EnvPoint { x: 0.5, y: 0.5, tension: 0.0 },
                EnvPoint { x: 1.0, y: 0.0, tension: 0.0 },
            ],
        };
        at::mixdown_envelopes(&mut v, &vol, &ae::Envelope::default(), &ae::Envelope::default());
        let vn = v.audio.frames();
        assert!((rms_of(&v.audio.channels[0], 0, vn / 4) - 0.5 / 2.0f64.sqrt()).abs() < 0.01);
        assert!(rms_of(&v.audio.channels[0], vn - vn / 50, vn) < 0.01);

        let mut ln = noise_doc(0.5, 0.0, 44100.0, 3);
        for i in (50..ln.audio.channels[0].len()).step_by(100) {
            ln.audio.channels[0][i] = 0.9;
        }
        let mut plain = ln.clone();
        ae::normalize(&mut plain, ae::Range::default(), 0.0);
        assert!(at::lossy_normalize(&mut ln, ae::Range::default(), 30.0) > 1.5);
        assert!(rms_of(&ln.audio.channels[0], 0, ln.audio.frames())
            > 1.5 * rms_of(&plain.audio.channels[0], 0, plain.audio.frames()));
        assert!(ae::peak(&ln.audio, ae::Range::new(0, ln.audio.frames())) <= 1.0);

        let mut mono = sine_doc(440.0, 0.05, 44100.0, 0.5);
        assert!(at::mono_if_mono(&mut mono, 1.0e-6) && mono.audio.num_channels() == 1);
        let mut st = ramp_doc(10);
        assert!(!at::mono_if_mono(&mut st, 1.0e-6));
    }

    #[test]
    fn noise_gating_and_regions() {
        let sr = 44100.0;
        let mut d = sine_doc(300.0, 0.7, sr, 0.5);
        let hiss = noise_doc(0.7, 0.001, sr, 3);
        for c in 0..2 {
            for i in (0.2 * sr) as i64..(0.5 * sr) as i64 {
                d.audio.channels[c][i as usize] = hiss.audio.channels[c][i as usize];
            }
        }
        let thr = at::acquire_noise_threshold(&d.audio, ae::Range::new((0.25 * sr) as i64, (0.45 * sr) as i64));
        assert!(thr > 0.0005 && thr < 0.0015, "threshold {thr}");
        let parts = at::quiet_parts(&d.audio, ae::Range::default(), thr * 1.1, 0.05);
        assert_eq!(parts.len(), 1);

        let mut g = d.clone();
        assert_eq!(at::gate_noise(&mut g, ae::Range::default(), thr * 1.1), 1);
        assert_eq!(rms_of(&g.audio.channels[0], (0.3 * sr) as i64, (0.4 * sr) as i64), 0.0);

        let mut t = d.clone();
        let n = at::trim_noise_and_slice(&mut t, ae::Range::default(), thr * 1.1);
        assert_eq!(n, 2);
        assert!((t.audio.seconds() - 0.41).abs() < 0.03);

        let mut r = sine_doc(300.0, 1.0, sr, 0.1);
        ae::add_region(&mut r, ae::Range::new(0, 10000), "a");
        ae::add_region(&mut r, ae::Range::new(20000, 30000), "b");
        assert_eq!(at::normalize_regions(&mut r), 2);
        assert!((ae::peak(&r.audio, ae::Range::new(0, 10000)) - 1.0).abs() < 1e-3);
        assert!(ae::peak(&r.audio, ae::Range::new(12000, 18000)) < 0.11);
        assert_eq!(at::perfect_regions(&mut r), 2);
        assert!(r.audio.channels[0][r.markers[0].start as usize].abs() < 0.05);
    }

    #[test]
    fn eq_and_unharmonics() {
        let sr = 44100.0;
        let mut d = sine_doc(200.0, 1.0, sr, 0.25);
        let hi = sine_doc(8000.0, 1.0, sr, 0.25);
        for c in 0..2 {
            for i in 0..d.audio.channels[0].len() {
                d.audio.channels[c][i] += hi.audio.channels[c][i];
            }
        }
        let mut eq = at::EqSettings::new();
        eq.freq_scale = 1.0;
        let split = at::curve_position(1000.0, 1.0, sr);
        eq.gain.points = vec![
            EnvPoint { x: 0.0, y: 0.5, tension: 0.0 },
            EnvPoint { x: split, y: 0.5, tension: 0.0 },
            EnvPoint { x: split + 0.01, y: 0.0, tension: 0.0 },
            EnvPoint { x: 1.0, y: 0.0, tension: 0.0 },
        ];
        at::equalize(&mut d, ae::Range::default(), &eq, None);
        let n = d.audio.frames();
        let (a, b) = (n / 4, 3 * n / 4);
        assert!((tone_level(&d.audio.channels[0], a, b, 200.0, sr) - 0.25).abs() < 0.01);
        assert!(tone_level(&d.audio.channels[0], a, b, 8000.0, sr) < 0.0025);

        let mut t = sine_doc(1234.0, 0.5, sr, 0.3);
        let before = t.audio.channels[0].clone();
        let mut flat = at::EqSettings::new();
        flat.gain = ae::Envelope::flat(0.5);
        at::equalize(&mut t, ae::Range::default(), &flat, None);
        let mut err = 0.0f64;
        for i in 0..before.len() {
            err = err.max((before[i] - t.audio.channels[0][i]).abs() as f64);
        }
        assert!(err < 1e-4, "flat eq err {err}");

        assert!((at::curve_frequency(at::curve_position(440.0, 0.6, sr), 0.6, sr) - 440.0).abs() < 0.5);
        let u = at::unharmonics_curve(100.0, 1, 1.0, sr);
        assert!(u.at(at::curve_position(300.0, 1.0, sr)) > 0.45);
        assert!(u.at(at::curve_position(350.0, 1.0, sr)) < 0.05);
    }

    #[test]
    fn reverb_blur() {
        let sr = 44100.0;
        let mut d = ae::Document::new();
        d.audio = ae::silence(2, sr, sr as i64);
        d.audio.channels[0][1000] = 1.0;
        d.audio.channels[1][1000] = 1.0;
        let mut rv = at::ReverbSettings::default();
        rv.length = 0.5;
        rv.dry = 1.0;
        rv.wet = 0.5;
        rv.add_tail = true;
        let before = d.audio.frames();
        at::convolution_reverb(&mut d, ae::Range::new(0, before), &rv, None);
        assert_eq!(d.audio.frames(), before + (0.5 * sr) as i64);
        assert!((d.audio.channels[0][1000] - 1.0).abs() < 0.1);
        assert!(rms_of(&d.audio.channels[0], 2000, 10000) > 1e-4);
        assert!(rms_of(&d.audio.channels[0], 1000 + (0.6 * sr) as i64, before) < 1e-6);

        let mut b = ae::Document::new();
        b.audio = ae::silence(1, sr, sr as i64);
        for i in 0..2000 {
            b.audio.channels[0][10000 + i] = (i as f32 * 0.1).sin() * 0.5;
        }
        let mut bs = at::BlurSettings::default();
        bs.amount = 0.1;
        at::blur(&mut b, ae::Range::default(), &bs, None);
        assert!(rms_of(&b.audio.channels[0], 14000, 18000) > 1e-3);
    }

    #[test]
    fn denoise_declip_declick() {
        let sr = 44100.0;
        let noise = noise_doc(2.0, 0.02, sr, 9);
        let tone = sine_doc(440.0, 2.0, sr, 0.3);
        let mut d = tone.clone();
        for c in 0..2 {
            for i in 0..d.audio.channels[0].len() {
                d.audio.channels[c][i] += noise.audio.channels[c][i];
            }
        }
        // the first 0.5 s: noise only (the profile)
        for ch in &mut d.audio.channels {
            for i in 0..(0.5 * sr) as i64 {
                ch[i as usize] = noise.audio.channels[0][i as usize];
            }
        }
        let profile = at::acquire_noise_profile(&d.audio, ae::Range::new(0, (0.5 * sr) as i64), 4096);
        assert!(profile.valid());
        let mut s = at::DenoiseSettings::default();
        s.amount = 1.0;
        at::denoise(&mut d, ae::Range::default(), &profile, &s, None);
        let (a, b) = (sr as i64, (1.8 * sr) as i64);
        assert!((tone_level(&d.audio.channels[0], a, b, 440.0, sr) - 0.3).abs() < 0.03);
        assert!(rms_of(&d.audio.channels[0], 2000, (0.45 * sr) as i64) < 0.02 * 0.2);
        let mut resid = 0.0f64;
        for i in a..b {
            let e = d.audio.channels[0][i as usize] - tone.audio.channels[0][i as usize];
            resid += e as f64 * e as f64;
        }
        assert!((resid / (b - a) as f64).sqrt() < 0.02 * 0.5);

        // declipper: a clipped sine gets its peaks back
        let mut c = sine_doc(100.0, 0.1, sr, 1.0);
        for ch in &mut c.audio.channels {
            for v in ch.iter_mut() {
                *v = v.clamp(-0.7, 0.7);
            }
        }
        assert!(at::declip(&mut c.audio, ae::Range::default(), 0.99, false, false) > 0);
        assert!(ae::peak(&c.audio, ae::Range::new(0, c.audio.frames())) > 0.85);

        let mut loud = sine_doc(100.0, 0.1, sr, 1.5);
        for ch in &mut loud.audio.channels {
            for v in ch.iter_mut() {
                *v = v.clamp(-0.95, 0.95);
            }
        }
        let mut vocal = loud.clone();
        assert!(at::declip(&mut loud.audio, ae::Range::default(), 0.99, false, true) > 0);
        let lp = ae::peak(&loud.audio, ae::Range::new(0, loud.audio.frames()));
        assert!(lp <= 1.0 && lp > 0.96, "loud peak {lp}");
        assert!(at::declip(&mut vocal.audio, ae::Range::default(), 0.99, true, false) > 0);
        assert!(ae::peak(&vocal.audio, ae::Range::new(0, vocal.audio.frames())) <= 0.95 * 0.99 * 1.42);

        // declicker: a single spike in a sine is removed
        let mut k = sine_doc(200.0, 0.2, sr, 0.3);
        k.audio.channels[0][4000] += 0.6;
        assert!(at::declick(&mut k.audio, ae::Range::default(), 0.5) >= 1);
        let expected = 0.3 * (2.0 * std::f64::consts::PI * 200.0 * 4000.0 / sr).sin() as f32;
        assert!((k.audio.channels[0][4000] - expected).abs() < 0.05);
    }

    #[test]
    fn vocal_denoise_and_match_spectrum() {
        let sr = 44100.0;
        let noise = noise_doc(2.0, 0.03, sr, 5);
        let mut tone = sine_doc(300.0, 2.0, sr, 0.3);
        // syllables: 150 ms on, 100 ms off
        for ch in &mut tone.audio.channels {
            for i in 0..ch.len() {
                let t = (i as f64 / sr) % 0.25;
                ch[i] *= if t < 0.15 { (std::f64::consts::PI * t / 0.15).sin() as f32 } else { 0.0 };
            }
        }
        let mut d = tone.clone();
        for c in 0..2 {
            for i in 0..d.audio.channels[0].len() {
                d.audio.channels[c][i] += noise.audio.channels[c][i];
            }
        }
        let mut v = d.clone();
        at::vocal_denoise(&mut v, ae::Range::default(), 1.0, None);
        let (a, b) = ((0.8 * sr) as i64, (1.8 * sr) as i64);
        let mut before = 0.0;
        let mut after = 0.0;
        for i in a..b {
            let e0 = d.audio.channels[0][i as usize] - tone.audio.channels[0][i as usize];
            let e1 = v.audio.channels[0][i as usize] - tone.audio.channels[0][i as usize];
            before += e0 * e0;
            after += e1 * e1;
        }
        assert!(after < before * 0.35, "after {after} before {before}");
        let mut n = d.clone();
        at::vocal_denoise(&mut n, ae::Range::default(), -1.0, None);
        assert!(tone_level(&n.audio.channels[0], a, b, 300.0, sr) < 0.5 * tone_level(&d.audio.channels[0], a, b, 300.0, sr));

        // match spectrum: white noise matched to a low-passed noise gets darker
        let mut reference = noise_doc(1.0, 0.2, sr, 11);
        let mut lp = at::EqSettings::new();
        let split = at::curve_position(1000.0, 1.0, sr);
        lp.gain.points = vec![
            EnvPoint { x: 0.0, y: 0.5, tension: 0.0 },
            EnvPoint { x: split, y: 0.5, tension: 0.0 },
            EnvPoint { x: split + 0.05, y: 0.1, tension: 0.0 },
            EnvPoint { x: 1.0, y: 0.1, tension: 0.0 },
        ];
        at::equalize(&mut reference, ae::Range::default(), &lp, None);
        let mut w = noise_doc(1.0, 0.2, sr, 13);
        at::match_spectrum(&mut w, ae::Range::default(), &reference.audio, 1.0, 1.0 / 3.0, None);
        let hp_ratio = |x: &[f32]| {
            let mut e = 0.0;
            let mut h = 0.0;
            for i in 1..x.len() {
                e += x[i] as f64 * x[i] as f64;
                h += (x[i] - x[i - 1]) as f64 * (x[i] - x[i - 1]) as f64;
            }
            h / e.max(1e-12)
        };
        let white = noise_doc(1.0, 0.2, sr, 13);
        assert!(hp_ratio(&w.audio.channels[0]) < 0.5 * hp_ratio(&white.audio.channels[0]));
    }

    #[test]
    fn claw_drumloop_loop_tuner() {
        let sr = 44100.0;
        // claw: 120 bpm, period 1 beat, trash 4/4: a quarter of every beat goes
        let mut d = sine_doc(220.0, 2.0, sr, 0.3);
        let mut c = at::ClawSettings::default();
        c.snap_to_markers = false;
        at::claw_machine(&mut d, ae::Range::default(), &c, 120.0, None);
        assert!((d.audio.seconds() - 1.5).abs() < 0.01);
        let mut full = sine_doc(220.0, 2.0, sr, 0.3);
        c.compensation = 1.0;
        c.resample = true;
        at::claw_machine(&mut full, ae::Range::default(), &c, 120.0, None);
        assert!((full.audio.seconds() - 2.0).abs() < 0.01);

        // drumloop stretch: 4 hits at 0, .25, .5, .75 s -> ratio 2 -> hits at 0, .5, 1, 1.5 s
        let mut loop_doc = ae::Document::new();
        loop_doc.audio = ae::silence(1, sr, sr as i64);
        for h in 0..4 {
            for i in 0..2000 {
                loop_doc.audio.channels[0][(h * sr as usize / 4 + i)] = (i as f32 * 0.3).sin() * (-(i as f32) / 400.0).exp();
            }
        }
        for h in 1..4 {
            ae::add_marker(&mut loop_doc, h * sr as i64 / 4, "");
        }
        let mut ds = at::DrumStretchSettings::default();
        ds.ratio = 2.0;
        at::drumloop_stretch(&mut loop_doc, ae::Range::default(), &ds, None);
        assert!((loop_doc.audio.seconds() - 2.0).abs() < 0.001);
        for h in 0..4 {
            let at = h * sr as i64 / 2;
            let expected = (5.0f32 * 0.3).sin() * (-5.0f32 / 400.0).exp();
            assert!((loop_doc.audio.channels[0][(at + 5) as usize] - expected).abs() < 0.05, "hit {h}");
        }
        assert_eq!(loop_doc.markers.len(), 3);
        assert!((loop_doc.markers[0].start - sr as i64 / 2).abs() <= 1);

        // loop tuner: a loop over a sine whose end does not match its start gets a smooth seam
        let mut t = sine_doc(100.0, 1.0, sr, 0.5);
        ae::set_loop(&mut t, ae::Range::new(20000, 30123));
        let mut lt = at::LoopTuneSettings::default();
        lt.blur_order = 1;
        at::tune_loop(&mut t, ae::Range::default(), &lt, None);
        assert!(t.has_loop());
        let x = &t.audio.channels[0];
        let jump = (x[(t.loop_end - 1) as usize] - x[(t.loop_start - 1) as usize]).abs();
        assert!(jump < 0.02, "jump {jump}");
    }

    #[test]
    fn paste_mix_envelope_and_spectral() {
        let sr = 44100.0;
        // envelope: e = 1 at the start (all clipboard), 0 at the end (all original)
        let mut d = sine_doc(440.0, 1.0, sr, 0.5);
        let clip = sine_doc(2000.0, 1.0, sr, 0.5).audio;
        let mut mix = ae::Envelope::default();
        mix.points = vec![
            EnvPoint { x: 0.0, y: 1.0, tension: 0.0 },
            EnvPoint { x: 1.0, y: 0.0, tension: 0.0 },
        ];
        let r = at::paste_mix_envelope(&mut d, 0, &clip, &mix);
        assert_eq!(r.start, 0);
        assert_eq!(r.end, clip.frames());
        let n = d.audio.frames();
        let x = &d.audio.channels[0];
        assert!(tone_level(x, 0, 2205, 2000.0, sr) > 0.4 && tone_level(x, 0, 2205, 440.0, sr) < 0.06);
        assert!(tone_level(x, n - 2205, n, 440.0, sr) > 0.4 && tone_level(x, n - 2205, n, 2000.0, sr) < 0.06);

        let mut short_doc = sine_doc(440.0, 0.5, sr, 0.5);
        let half = short_doc.audio.frames() / 2;
        at::paste_mix_envelope(&mut short_doc, half, &clip, &ae::Envelope::flat(0.5));
        assert_eq!(short_doc.audio.frames(), (0.25 * sr) as i64 + clip.frames());

        // spectral: the clipboard above ~1 kHz, the original below
        let mut s = sine_doc(300.0, 1.0, sr, 0.5);
        for i in 0..s.audio.channels[0].len() {
            for ch in &mut s.audio.channels {
                ch[i] += 0.5 * (2.0 * std::f64::consts::PI * 3000.0 * i as f64 / sr).sin() as f32;
            }
        }
        let mut c2 = ae::Document::new();
        c2.audio = ae::silence(s.audio.num_channels() as i32, sr, s.audio.frames());
        for i in 0..c2.audio.channels[0].len() {
            for ch in &mut c2.audio.channels {
                ch[i] = 0.5 * (2.0 * std::f64::consts::PI * 5000.0 * i as f64 / sr).sin() as f32;
            }
        }
        let k = at::curve_position(1000.0, 1.0, sr);
        let mut band = ae::Envelope::default();
        band.points = vec![
            EnvPoint { x: 0.0, y: 0.0, tension: 0.0 },
            EnvPoint { x: k - 0.02, y: 0.0, tension: 0.0 },
            EnvPoint { x: k + 0.02, y: 1.0, tension: 0.0 },
            EnvPoint { x: 1.0, y: 1.0, tension: 0.0 },
        ];
        at::paste_mix_spectral(&mut s, 0, &c2.audio, &band, 1.0, None);
        let y = &s.audio.channels[0];
        let (a, b) = ((0.25 * sr) as i64, (0.75 * sr) as i64);
        assert!(tone_level(y, a, b, 300.0, sr) > 0.4);
        assert!(tone_level(y, a, b, 3000.0, sr) < 0.05);
        assert!(tone_level(y, a, b, 5000.0, sr) > 0.4);
    }

    #[test]
    fn scratch_envelope() {
        let mut d = ramp_doc(1000);
        let original = d.audio.channels[0].clone();
        let mut forwards = ae::Envelope::default();
        forwards.points = vec![
            EnvPoint { x: 0.0, y: 0.0, tension: 0.0 },
            EnvPoint { x: 1.0, y: 1.0, tension: 0.0 },
        ];
        at::scratch(&mut d, &forwards, None);
        let mut err = 0.0f64;
        for i in 0..original.len() {
            err = err.max((d.audio.channels[0][i] - original[i]).abs() as f64);
        }
        assert!(err < 0.01);
        let mut backwards = ae::Envelope::default();
        backwards.points = vec![
            EnvPoint { x: 0.0, y: 1.0, tension: 0.0 },
            EnvPoint { x: 1.0, y: 0.0, tension: 0.0 },
        ];
        at::scratch(&mut d, &backwards, None);
        assert!((d.audio.channels[0][0] - *original.last().unwrap()).abs() < 0.01);
        assert!((*d.audio.channels[0].last().unwrap() - original[0]).abs() < 0.01);
        // twice as fast: the average of each pair (no aliasing), then held at the end
        let mut f = ramp_doc(1000);
        let mut fast = ae::Envelope::default();
        fast.points = vec![
            EnvPoint { x: 0.0, y: 0.0, tension: 0.0 },
            EnvPoint { x: 0.5, y: 1.0, tension: 0.0 },
            EnvPoint { x: 1.0, y: 1.0, tension: 0.0 },
        ];
        at::scratch(&mut f, &fast, None);
        assert!((f.audio.channels[0][900] - *original.last().unwrap()).abs() < 0.01);
    }

    #[test]
    fn stretch_tool_and_formants() {
        let sr = 44100.0;
        let mut d = sine_doc(440.0, 1.0, sr, 0.5);
        let mut s = at::StretchSettings::default();
        s.length_ratio = 1.5;
        at::stretch_tool(&mut d, ae::Range::default(), &s, None);
        assert!((d.audio.seconds() - 1.5).abs() < 0.02, "seconds {}", d.audio.seconds());
        let mut e = sine_doc(440.0, 1.0, sr, 0.5);
        s.insert = false;
        at::stretch_tool(&mut e, ae::Range::default(), &s, None);
        assert_eq!(e.audio.frames(), sr as i64);
        let mut f = sine_doc(440.0, 1.0, sr, 0.5);
        let mut rs = at::StretchSettings::default();
        rs.resample = true;
        rs.semitones = 12.0;
        at::stretch_tool(&mut f, ae::Range::default(), &rs, None);
        assert!((f.audio.seconds() - 0.5).abs() < 0.01);

        // formants: a buzz through a fixed resonance at 1.5 kHz, shifted up 5 st
        let mut v = ae::Document::new();
        v.audio = ae::silence(1, sr, sr as i64);
        {
            let mut y1 = 0.0f64;
            let mut y2 = 0.0f64;
            let w = 2.0 * std::f64::consts::PI * 1500.0 / sr;
            let rr = 0.995;
            for i in 0..v.audio.channels[0].len() {
                let x = if i % 200 == 0 { 1.0 } else { 0.0 };
                let y = x + 2.0 * rr * w.cos() * y1 - rr * rr * y2;
                y2 = y1;
                y1 = y;
                v.audio.channels[0][i] = (y * 0.02) as f32;
            }
        }
        let mut plain = v.clone();
        let mut kept = v.clone();
        let mut ps = at::StretchSettings::default();
        ps.semitones = 5.0;
        at::stretch_tool(&mut plain, ae::Range::default(), &ps, None);
        ps.preserve_formants = true;
        at::stretch_tool(&mut kept, ae::Range::default(), &ps, None);
        let band = |doc: &ae::Document, lo: f64, hi: f64| {
            let mut e2 = 0.0;
            let mut hz = lo;
            while hz <= hi {
                e2 += tone_level(&doc.audio.channels[0], 8820, 35280, hz, sr).powi(2);
                hz += 25.0;
            }
            e2
        };
        let shifted = 1500.0 * 2.0f64.powf(5.0 / 12.0);
        let plain_ratio = band(&plain, 1300.0, 1700.0) / band(&plain, shifted - 200.0, shifted + 200.0).max(1e-12);
        let kept_ratio = band(&kept, 1300.0, 1700.0) / band(&kept, shifted - 200.0, shifted + 200.0).max(1e-12);
        assert!(kept_ratio > 2.0 * plain_ratio, "kept {kept_ratio} plain {plain_ratio}");
    }

    #[test]
    fn eq_phases() {
        // a flat +180 degree phase curve inverts the audio (magnitudes unchanged)
        let mut d = sine_doc(1000.0, 0.5, 44100.0, 0.5);
        let orig = d.audio.channels[0].clone();
        let mut s = at::EqSettings::new();
        s.gain = ae::Envelope::flat(0.5);
        s.smooth = false;
        s.phase = ae::Envelope::flat(1.0);
        at::equalize(&mut d, ae::Range::default(), &s, None);
        let mut err = 0.0f64;
        for i in 4410..orig.len() - 4410 {
            err = err.max((d.audio.channels[0][i] + orig[i]).abs() as f64);
        }
        assert!(err < 0.01, "phase err {err}");
    }
}

// ---------------------------------------------------------------- TimeStretch (the Signalsmith core)

mod time_stretch_tests {
    use crate::time_stretch::{stretch_channels, SignalsmithStretch};

    fn sine(hz: f64, seconds: f64, rate: f64) -> Vec<f32> {
        (0..(seconds * rate) as i64)
            .map(|i| (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin() as f32)
            .collect()
    }

    /// The strongest frequency in [lo, hi] (Hann-windowed DFT, 0.5 Hz steps), as the C++ warp tests measure.
    fn zero_cross_freq(x: &[f32], rate: f64, lo: f64, hi: f64) -> f64 {
        let from = x.len() / 4;
        let to = 3 * x.len() / 4;
        let n = to - from;
        let mut best = lo;
        let mut best_p = -1.0;
        let mut f = lo;
        while f <= hi {
            let (mut re, mut im) = (0.0, 0.0);
            for i in 0..n {
                let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos();
                let ph = 2.0 * std::f64::consts::PI * f * i as f64 / rate;
                re += w * x[from + i] as f64 * ph.cos();
                im += w * x[from + i] as f64 * ph.sin();
            }
            if re * re + im * im > best_p {
                best_p = re * re + im * im;
                best = f;
            }
            f += 0.5;
        }
        best
    }

    #[test]
    fn stretch_keeps_length_and_pitch() {
        let rate = 44100.0;
        let x = sine(440.0, 0.5, rate);
        for ratio in [0.75, 1.0, 1.5, 2.0] {
            let out = stretch_channels(&[x.clone()], rate, (x.len() as f64 * ratio).round() as i64);
            assert_eq!(out[0].len(), (x.len() as f64 * ratio).round() as usize);
            let f = zero_cross_freq(&out[0], rate, 300.0, 600.0);
            assert!((f - 440.0).abs() < 5.0, "ratio {ratio}: {f} Hz");
        }
    }

    #[test]
    fn transpose_shifts_the_pitch_ratio() {
        let rate = 44100.0;
        let x = sine(440.0, 0.5, rate);
        for semitones in [-12.0f32, 7.0, 12.0] {
            let mut e = SignalsmithStretch::new(1);
            e.configure(1, 4096, 1024);
            e.set_transpose_semitones(semitones, 0.0);
            let mut out = vec![0.0f32; x.len()];
            {
                let inputs = [x.as_slice()];
                let mut outputs = [out.as_mut_slice()];
                assert!(e.exact(&inputs, x.len() as i32, &mut outputs, x.len() as i32));
            }
            let want = 440.0 * 2.0f64.powf(semitones as f64 / 12.0);
            let f = zero_cross_freq(&out, rate, want * 0.7, want * 1.3);
            assert!((f - want).abs() < 10.0, "{semitones} st: {f} vs {want}");
        }
    }

    #[test]
    fn latency_accounting() {
        let mut e = SignalsmithStretch::new(1);
        e.configure(2, 2048, 512);
        assert_eq!(e.block_samples(), 2048);
        assert_eq!(e.interval_samples(), 512);
        assert!(e.input_latency() >= 0 && e.output_latency() >= 0);
        for rate in [0.5f32, 1.0, 2.0] {
            let want = e.input_latency() + (rate * e.output_latency() as f32) as i32;
            assert_eq!(e.output_seek_length(rate), want);
        }
    }

    #[test]
    fn formant_compensation_keeps_the_resonance() {
        let rate = 44100.0;
        // a buzz through a fixed resonance at 1.5 kHz
        let n = rate as usize;
        let mut v = vec![0.0f32; n];
        let mut y1 = 0.0f64;
        let mut y2 = 0.0f64;
        let w = 2.0 * std::f64::consts::PI * 1500.0 / rate;
        let rr = 0.995;
        for (i, sample) in v.iter_mut().enumerate() {
            let x = if i % 200 == 0 { 1.0 } else { 0.0 };
            let y = x + 2.0 * rr * w.cos() * y1 - rr * rr * y2;
            y2 = y1;
            y1 = y;
            *sample = (y * 0.02) as f32;
        }
        let band = |x: &[f32], lo: f64, hi: f64| {
            let mut e = 0.0;
            let mut hz = lo;
            while hz <= hi {
                let mut re = 0.0;
                let mut im = 0.0;
                for (i, &s) in x.iter().enumerate().skip(8820).take(26460) {
                    let ph = 2.0 * std::f64::consts::PI * hz * i as f64 / rate;
                    re += s as f64 * ph.cos();
                    im += s as f64 * ph.sin();
                }
                e += re * re + im * im;
                hz += 25.0;
            }
            e
        };
        let shifted = 1500.0 * 2.0f64.powf(5.0 / 12.0);
        let render = |compensate: bool| {
            let mut e = SignalsmithStretch::new(1);
            e.configure(1, 4096, 1024);
            e.set_transpose_semitones(5.0, 0.0);
            e.set_formant_factor(1.0, compensate);
            let mut out = vec![0.0f32; n];
            {
                let inputs = [v.as_slice()];
                let mut outputs = [out.as_mut_slice()];
                e.exact(&inputs, n as i32, &mut outputs, n as i32);
            }
            band(&out, 1300.0, 1700.0) / band(&out, shifted - 200.0, shifted + 200.0).max(1e-12)
        };
        let plain = render(false);
        let kept = render(true);
        assert!(kept > 1.2 * plain, "kept {kept} plain {plain}");
    }

    #[test]
    fn tonality_limit_keeps_the_output_finite() {
        let rate = 44100.0;
        let x = sine(1000.0, 0.25, rate);
        let mut e = SignalsmithStretch::new(1);
        e.configure(1, 2048, 512);
        e.set_transpose_factor(1.5, 0.1); // tonality limit at 0.1 x the rate
        let mut out = vec![0.0f32; x.len()];
        {
            let inputs = [x.as_slice()];
            let mut outputs = [out.as_mut_slice()];
            e.exact(&inputs, x.len() as i32, &mut outputs, x.len() as i32);
        }
        assert!(out.iter().all(|v| v.is_finite()));
        assert!(out.iter().any(|v| *v != 0.0));
    }
}

// ---------------------------------------------------------------- AudioToMidi (tests/AudioToMidi189bTests.inc)

mod audio_to_midi_tests {
    use crate::audio_to_midi as a2m;

    #[test]
    fn windows_are_stitched_on_an_exact_time_grid() {
        for samples in [1000i64, a2m::WINDOW_SAMPLES as i64, a2m::WINDOW_STRIDE as i64 * 3 + 517] {
            let ramp: Vec<f32> = (0..samples).map(|i| i as f32).collect();
            const PER_WINDOW: i32 = 172;
            let mut calls = 0;
            let last = std::cell::Cell::new(0.0);
            let mut pg = a2m::Posteriorgram::default();
            let ok = a2m::run_model(
                &ramp,
                PER_WINDOW,
                |input, note, onset| {
                    calls += 1;
                    for f in 0..PER_WINDOW {
                        for b in 0..a2m::KEYS {
                            let at = (f * a2m::HOP).min(a2m::WINDOW_SAMPLES - 1);
                            let v = input[at as usize];
                            note[(f * a2m::KEYS + b) as usize] = if v == 0.0 && at < a2m::OVERLAP_SAMPLES / 2 { -1.0 } else { v };
                            onset[(f * a2m::KEYS + b) as usize] = b as f32;
                        }
                    }
                    true
                },
                Some(&|p| last.set(p)),
                &mut pg,
            );
            assert!(ok);
            assert_eq!(calls, a2m::num_windows(samples));
            assert_eq!(last.get(), 1.0);
            assert_eq!(pg.frames, ((samples + a2m::HOP as i64 - 1) / a2m::HOP as i64) as i32);
            let mut worst = 0.0f64;
            for k in 0..pg.frames {
                let expected = (k as i64 * a2m::HOP as i64).min(samples - 1) as f64;
                let got = pg.note[k as usize * a2m::KEYS as usize] as f64;
                if (k as i64 * a2m::HOP as i64) < samples - a2m::HOP as i64 {
                    worst = worst.max((got - expected).abs());
                }
                assert_eq!(pg.onset[k as usize * a2m::KEYS as usize + 7], 7.0);
            }
            assert!(worst <= a2m::HOP as f64 / 2.0);
        }
    }

    #[test]
    fn model_stop_ends_the_run() {
        let audio = vec![0.1f32; a2m::WINDOW_STRIDE as usize * 5];
        let mut calls = 0;
        let mut pg = a2m::Posteriorgram::default();
        let ok = a2m::run_model(
            &audio,
            172,
            |_, _, _| {
                calls += 1;
                calls < 2
            },
            None,
            &mut pg,
        );
        assert!(!ok);
        assert_eq!(calls, 2);
    }

    fn empty_pg(frames: i32) -> a2m::Posteriorgram {
        let mut pg = a2m::Posteriorgram {
            frames,
            ..Default::default()
        };
        pg.note = vec![0.0; frames as usize * a2m::KEYS as usize];
        pg.onset = pg.note.clone();
        pg
    }

    fn paint(pg: &mut a2m::Posteriorgram, key: i32, from: i32, to: i32, level: f32, onset: f32) {
        let b = key - a2m::LOWEST_KEY;
        for t in from..to {
            pg.note[(t * a2m::KEYS + b) as usize] = level;
        }
        if onset > 0.0 {
            pg.onset[(from * a2m::KEYS + b) as usize] = onset;
        }
    }

    #[test]
    fn basic_pitch_note_creation() {
        let frame_seconds = a2m::HOP as f64 / a2m::MODEL_RATE;
        let mut pg = empty_pg(400);
        paint(&mut pg, 60, 20, 80, 0.8, 0.9); // a clear note with an onset
        paint(&mut pg, 64, 100, 105, 0.8, 0.9); // too short (5 frames < 11)
        paint(&mut pg, 67, 150, 220, 0.6, 0.0); // no onset: only the melodia trick finds it
        paint(&mut pg, 48, 250, 300, 0.2, 0.9); // below the frame threshold: no note
        let mut options = a2m::NoteOptions::default();
        options.infer_onsets = false;
        let notes = a2m::notes_from_posteriorgram(&pg, &options, 0.0);
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].key, 60);
        assert!((notes[0].start - 20.0 * frame_seconds).abs() < 1e-9);
        assert!((notes[0].end - 80.0 * frame_seconds).abs() < 1e-9);
        assert!((notes[0].velocity - 0.8).abs() < 1e-6);
        assert_eq!(notes[1].key, 67);
        assert!((notes[1].start - 150.0 * frame_seconds).abs() < 1e-9);

        options.melodia_trick = false;
        let notes = a2m::notes_from_posteriorgram(&pg, &options, 0.0);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].key, 60);

        options.min_key = 61;
        assert!(a2m::notes_from_posteriorgram(&pg, &options, 0.0).is_empty());
        assert!(a2m::options_for(a2m::Mode::Melody).melodia_trick);
        assert!(!a2m::options_for(a2m::Mode::Harmony).melodia_trick);
        assert_eq!(a2m::options_for(a2m::Mode::Melody).onset_threshold, 0.7);
        assert_eq!(a2m::options_for(a2m::Mode::Harmony).frame_threshold, 0.4);
    }

    #[test]
    fn melody_keeps_one_note_at_a_time() {
        let notes = vec![
            a2m::Note { start: 0.00, end: 0.60, key: 40, velocity: 0.8, ..Default::default() },
            a2m::Note { start: 0.01, end: 0.55, key: 52, velocity: 0.4, ..Default::default() },
            a2m::Note { start: 0.50, end: 1.00, key: 43, velocity: 0.7, ..Default::default() },
            a2m::Note { start: 0.70, end: 0.80, key: 55, velocity: 0.3, ..Default::default() },
        ];
        let mono = a2m::monophonic(notes, 0.05);
        assert_eq!(mono.len(), 2);
        assert_eq!(mono[0].key, 40);
        assert!((mono[0].end - 0.50).abs() < 1e-9);
        assert_eq!(mono[1].key, 43);
        assert!((mono[1].end - 1.00).abs() < 1e-9);
        for i in 1..mono.len() {
            assert!(mono[i].start >= mono[i - 1].end);
        }
    }

    /// std::mt19937, so the drum test uses the same noise as the C++.
    struct Mt19937 {
        mt: [u32; 624],
        index: usize,
    }
    impl Mt19937 {
        fn new(seed: u32) -> Self {
            let mut mt = [0u32; 624];
            mt[0] = seed;
            for i in 1..624 {
                mt[i] = 1812433253u32
                    .wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 30))
                    .wrapping_add(i as u32);
            }
            Self { mt, index: 624 }
        }
        fn next_u32(&mut self) -> u32 {
            if self.index >= 624 {
                for i in 0..624 {
                    let y = (self.mt[i] & 0x8000_0000) | (self.mt[(i + 1) % 624] & 0x7fff_ffff);
                    self.mt[i] = self.mt[(i + 397) % 624] ^ (y >> 1) ^ if y & 1 != 0 { 0x9908_b0df } else { 0 };
                }
                self.index = 0;
            }
            let mut y = self.mt[self.index];
            self.index += 1;
            y ^= y >> 11;
            y ^= (y << 7) & 0x9d2c_5680;
            y ^= (y << 15) & 0xefc6_0000;
            y ^= y >> 18;
            y
        }
        fn noise(&mut self) -> f32 {
            (self.next_u32() as f64 / 4294967296.0 * 2.0 - 1.0) as f32
        }
    }

    #[test]
    fn drum_hits_are_found_and_told_apart() {
        let rate = 44100.0;
        let mut audio = vec![0.0f32; (rate * 8.0) as usize];
        let mut rng = Mt19937::new(189);
        let mut hits: Vec<(f64, i32)> = Vec::new();
        let beat = 0.5;
        for i in 0..16 {
            let t = 0.25 + i as f64 * beat;
            hits.push((t, if i % 2 == 0 { a2m::KICK_KEY } else { a2m::SNARE_KEY }));
            hits.push((t + beat / 2.0, a2m::HAT_KEY));
        }
        for &(time, key) in &hits {
            let start = (time * rate) as usize;
            let mut dull = 0.0f32;
            let mut duller = 0.0f32;
            let mut dullest = 0.0f32;
            for i in 0..(rate * 0.25) as usize {
                if start + i >= audio.len() {
                    break;
                }
                let s = i as f64 / rate;
                let v: f32 = if key == a2m::KICK_KEY {
                    ((2.0 * std::f64::consts::PI * 60.0 * s).sin() * (-s * 12.0).exp()) as f32
                } else if key == a2m::SNARE_KEY {
                    dull += 0.35 * (rng.noise() - dull);
                    duller += 0.35 * (dull - duller);
                    dullest += 0.35 * (duller - dullest);
                    ((0.5 * (2.0 * std::f64::consts::PI * 200.0 * s).sin() + 2.0 * dullest as f64)
                        * (-s * 18.0).exp()
                        * 1.0f64.min(s / 0.002)) as f32
                } else {
                    (0.4 * (rng.noise() - rng.noise()) * (-s as f32 * 60.0).exp()) as f32
                };
                audio[start + i] += 0.5 * v as f32;
            }
        }
        let found = a2m::drum_hits(&audio, rate, &a2m::DrumOptions::default());
        for key in [a2m::KICK_KEY, a2m::SNARE_KEY, a2m::HAT_KEY] {
            let mut expected = 0;
            let mut matched = 0;
            let mut got = 0;
            for &(time, k) in &hits {
                if k == key {
                    expected += 1;
                    if found.iter().any(|n| n.key == key && (n.start - time).abs() < 0.03) {
                        matched += 1;
                    }
                }
            }
            for n in &found {
                if n.key == key {
                    got += 1;
                }
            }
            assert!(matched >= expected - 1, "key {key}: recall {matched}/{expected}");
            assert!(got <= expected + 2, "key {key}: precision {got}/{expected}");
        }
        assert!(a2m::drum_hits(&[], rate, &a2m::DrumOptions::default()).is_empty());
    }

    // tests/AudioToMidi189bTests.inc: a2m189b_the_pattern_lands_under_the_clip
    #[test]
    fn the_pattern_lands_under_the_clip() {
        use lynx_core::song::{
            ChannelDef, Clip, ClipKind, InstrumentKind, PlaylistTrack, Song, PPQ, TICKS_PER_STEP,
        };
        let ppq = PPQ;
        let mut song = Song::default();
        song.channels.push(ChannelDef {
            name: "loop".into(),
            instrument: InstrumentKind::AudioClip,
            sample_path: "/x/loop.wav".into(),
            ..Default::default()
        });
        let clip = Clip {
            kind: ClipKind::Audio,
            channel: 0,
            track: 2,
            start: 4 * ppq,
            length: 8 * ppq,
            offset: ppq,
            ..Default::default()
        };
        song.playlist.push(clip.clone());
        song.playlist.push(Clip { track: 3, ..Default::default() });
        song.playlist_tracks.resize(4, PlaylistTrack::default());

        // 120 BPM, 44.1 kHz: one beat = 22050 frames
        let timing = a2m::ClipTiming {
            sample_rate: 44100.0,
            zero_frame: 0.0,
            frames_per_tick: 22050.0 / ppq as f64,
            span_frames: 22050.0 * 16.0,
            backwards: false,
        };
        let first = 22050;
        let notes = [
            a2m::Note { start: 0.0, end: 0.25, key: 60, velocity: 0.5, bends: vec![] },
            a2m::Note { start: 1.0, end: 1.5, key: 64, velocity: 0.9, bends: vec![] },
            a2m::Note { start: -0.6, end: -0.55, key: 70, velocity: 0.5, bends: vec![] },
            a2m::Note { start: 3.9, end: 9.0, key: 67, velocity: 0.5, bends: vec![] },
        ];
        let names = a2m::Names {
            pattern: "loop - Melody".into(),
            channel: "loop - Melody".into(),
            kick: "Kick".into(),
            snare: "Snare".into(),
            hat: "Hat".into(),
        };
        let place = a2m::Placement::default();
        assert_eq!(
            a2m::add_clip_pattern(&mut song, 0, "/x/other.wav", a2m::Mode::Melody, &notes, first, &timing, &names, &place),
            -1
        );
        let pattern = a2m::add_clip_pattern(&mut song, 0, "/x/loop.wav", a2m::Mode::Melody, &notes, first, &timing, &names, &place);
        assert_eq!(pattern, song.patterns.len() as i32 - 1);
        let p = &song.patterns[pattern as usize];
        assert_eq!(p.name, "loop - Melody");
        assert_eq!(p.notes.size(), 3); // (the one before the clip is left out)
        assert!(p.notes[0].start == 0 && p.notes[0].length == ppq / 2 && p.notes[0].key == 60);
        assert!(p.notes[1].start == 2 * ppq && p.notes[1].length == ppq);
        assert!(p.notes[2].start == (3.9 * 2.0 * ppq as f64).round() as i64);
        assert_eq!(p.notes[2].start + p.notes[2].length, 8 * ppq); // cut at the clip's end
        assert!(song.channels.size() == 2);
        assert_eq!(song.channels[1].instrument, InstrumentKind::Synth);
        assert_eq!(song.channels[1].name, "loop - Melody");
        assert_eq!(p.notes[0].channel, 1);
        // a new track right under the audio clip; the clips below move down
        assert_eq!(song.playlist[1].track, 4);
        let added = song.playlist[song.playlist.size() - 1].clone();
        assert!(added.kind == ClipKind::Pattern && added.pattern == pattern && added.track == 3);
        assert!(added.start == clip.start && added.length == clip.length);

        // drums: Kick, Snare and Hat channels, one step-long note per hit on the step grid's key
        let hits = [
            a2m::Note { start: 0.0, end: 0.06, key: a2m::KICK_KEY, velocity: 1.0, bends: vec![] },
            a2m::Note { start: 0.5, end: 0.56, key: a2m::SNARE_KEY, velocity: 0.8, bends: vec![] },
            a2m::Note { start: 0.75, end: 0.81, key: a2m::HAT_KEY, velocity: 0.5, bends: vec![] },
        ];
        let drums = a2m::add_clip_pattern(&mut song, 0, "/x/loop.wav", a2m::Mode::Drums, &hits, first, &timing, &names, &place);
        assert!(drums >= 0 && song.channels.size() == 5);
        assert_eq!(song.channels[2].instrument, InstrumentKind::Kick);
        assert_eq!(song.channels[3].instrument, InstrumentKind::Snare);
        assert_eq!(song.channels[4].instrument, InstrumentKind::Hat);
        let d = &song.patterns[drums as usize];
        assert!(d.notes.size() == 3 && d.notes[0].channel == 2 && d.notes[1].channel == 3 && d.notes[2].channel == 4);
        assert!(d.notes[1].key == 60 && d.notes[1].length == TICKS_PER_STEP && d.notes[1].start == ppq);

        // a clip that plays backwards mirrors the times
        let mut backwards = timing;
        backwards.backwards = true;
        let clip_first = a2m::clip_frames(&clip, &backwards, 22050 * 16);
        assert_eq!(clip_first.first, 22050 * 16 - 9 * 22050);
        assert_eq!(clip_first.count, 8 * 22050);

        // an audio clip channel cannot play the notes
        assert!(!a2m::can_play_notes(&song.channels[0]));
        assert!(a2m::can_play_notes(&song.channels[1]));
    }
}

// ---------------------------------------------------------------- TimeStretch.cpp wrapper (tests/Warp190ikTests.inc,
// Warp190cg, Stretch180d expectations)

mod time_stretch_wrapper_tests {
    use crate::time_stretch as ts;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn sine(hz: f64, seconds: f64, rate: f64) -> Vec<f32> {
        (0..(seconds * rate) as i64)
            .map(|i| (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin() as f32)
            .collect()
    }

    fn sample(x: &[f32], rate: f64) -> ts::SampleData {
        ts::SampleData {
            sample_rate: rate,
            left: x.to_vec(),
            ..Default::default()
        }
    }

    /// The strongest frequency in [lo, hi] (Hann DFT, 0.5 Hz steps).
    fn peak_freq(x: &[f32], rate: f64, lo: f64, hi: f64) -> f64 {
        let from = x.len() / 4;
        let to = 3 * x.len() / 4;
        let n = to - from;
        let mut best = lo;
        let mut best_p = -1.0;
        let mut f = lo;
        while f <= hi {
            let (mut re, mut im) = (0.0, 0.0);
            for i in 0..n {
                let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos();
                let ph = 2.0 * std::f64::consts::PI * f * i as f64 / rate;
                re += w * x[from + i] as f64 * ph.cos();
                im += w * x[from + i] as f64 * ph.sin();
            }
            if re * re + im * im > best_p {
                best_p = re * re + im * im;
                best = f;
            }
            f += 0.5;
        }
        best
    }

    #[test]
    fn warp_map_round_trip() {
        let map: ts::StretchMap = vec![(0.0, 0.0), (100.0, 150.0), (200.0, 200.0)];
        assert_eq!(ts::stretch_map_output(&map, 100.0), 150.0);
        assert_eq!(ts::stretch_map_source(&map, 150.0), 100.0);
        for x in [10.0, 50.0, 99.0, 150.0, 199.0] {
            assert!((ts::stretch_map_source(&map, ts::stretch_map_output(&map, x)) - x).abs() < 1e-9);
        }
    }

    #[test]
    fn warp_stretch_map_of_markers() {
        let warp = [
            ts::WarpPoint { seconds: 1.0, beats: 1.0 },
            ts::WarpPoint { seconds: 3.0, beats: 2.0 },
            ts::WarpPoint { seconds: 5.0, beats: 4.0 },
        ];
        let map = ts::warp_stretch_map(&warp, 1000.0, 100.0, 2000.0);
        assert!(map.len() >= 3, "{map:?}");
        assert_eq!(map[0], (0.0, 0.0));
        assert_eq!(*map.last().unwrap(), (1000.0, 2000.0));
        for i in 1..map.len() {
            assert!(map[i].0 > map[i - 1].0 && map[i].1 > map[i - 1].1);
        }
        // one tempo: no map
        let even = [
            ts::WarpPoint { seconds: 1.0, beats: 1.0 },
            ts::WarpPoint { seconds: 2.0, beats: 2.0 },
        ];
        assert!(ts::warp_stretch_map(&even, 1000.0, 100.0, 2000.0).is_empty());
    }

    #[test]
    fn time_stretch_keeps_length_and_pitch() {
        let rate = 44100.0;
        let x = sine(440.0, 0.5, rate);
        let out = ts::time_stretch(&sample(&x, rate), 1.5, ts::StretchMethod::General, 0.0, &Default::default()).unwrap();
        assert_eq!(out.frames(), (x.len() as f64 * 1.5).round() as i64);
        let f = peak_freq(&out.left, rate, 300.0, 600.0);
        assert!((f - 440.0).abs() < 5.0, "{f}");
        // near unity takes the resampling path
        let near = ts::time_stretch(&sample(&x, rate), 1.0005, ts::StretchMethod::General, 0.0, &Default::default()).unwrap();
        assert_eq!(near.frames(), (x.len() as f64 * 1.0005).round() as i64);
        assert!((peak_freq(&near.left, rate, 300.0, 600.0) - 440.0).abs() < 3.0);
    }

    #[test]
    fn time_stretch_mapped_follows_the_map() {
        let rate = 44100.0;
        let x = sine(440.0, 0.5, rate);
        let map: ts::StretchMap = vec![(0.0, 0.0), (11025.0, 12000.0), (22050.0, 26000.0)];
        let out = ts::time_stretch_mapped(&sample(&x, rate), &map, ts::StretchMethod::General, 0.0, &Default::default()).unwrap();
        assert_eq!(out.frames(), 26000);
        assert!((peak_freq(&out.left, rate, 300.0, 600.0) - 440.0).abs() < 8.0);
        // a map with an out-of-range segment falls back to the plain stretch
        let bad: ts::StretchMap = vec![(0.0, 0.0), (11025.0, 11025.0), (22050.0, 220500.0)];
        let plain = ts::time_stretch_mapped(&sample(&x, rate), &bad, ts::StretchMethod::General, 0.0, &Default::default()).unwrap();
        assert_eq!(plain.frames(), (x.len() as f64 * bad.last().unwrap().1 / x.len() as f64).round() as i64);
    }

    #[test]
    fn fl_mode_mapping() {
        use ts::StretchMethod::*;
        assert_eq!(ts::stretch_method_for_fl_mode(0), General);
        assert_eq!(ts::stretch_method_for_fl_mode(1), General);
        assert_eq!(ts::stretch_method_for_fl_mode(2), Mono);
        assert_eq!(ts::stretch_method_for_fl_mode(8), Mono);
        assert_eq!(ts::stretch_method_for_fl_mode(9), Mono);
        assert_eq!(ts::stretch_method_for_fl_mode(3), Transients);
        assert_eq!(ts::stretch_method_for_fl_mode(4), Transients);
        assert_eq!(ts::stretch_method_for_fl_mode(7), Transients);
        assert_eq!(ts::stretch_method_for_fl_mode(5), General);
        assert_eq!(ts::stretch_method_for_fl_mode(6), General);
        assert_eq!(ts::stretch_method_for_fl_mode(-1), General);
    }

    #[test]
    fn which_modes_bake_the_pitch() {
        use ts::{StretchMethod::*, WarpModeSettings};
        let measured = WarpModeSettings::default();
        assert!(ts::stretch_bakes_pitch(Beats, &measured));
        assert!(ts::stretch_bakes_pitch(Texture, &measured));
        let classic = WarpModeSettings { warp_law: WarpModeSettings::WARP_LAW_CLASSIC, ..measured.clone() };
        assert!(!ts::stretch_bakes_pitch(Texture, &classic));
        let mut pro = measured.clone();
        pro.complex_pro = true;
        assert!(ts::stretch_bakes_pitch(Complex, &pro));
        pro.warp_law = WarpModeSettings::WARP_LAW_CLASSIC;
        assert!(!ts::stretch_bakes_pitch(Complex, &pro));
        assert!(!ts::stretch_bakes_pitch(General, &measured));
    }

    #[test]
    fn preserve_grid_and_envelope_laws() {
        assert_eq!(ts::preserve_division_beats(0), 4.0);
        assert_eq!(ts::preserve_division_beats(3), 0.5);
        assert_eq!(ts::preserve_division_beats(5), 0.125);
        assert_eq!(ts::preserve_division_beats(6), 0.0);
        let cuts = ts::grid_cuts(10000, 20000, 16.0, 1.0, &|y| y * 0.5);
        assert!(!cuts.is_empty());
        for i in 1..cuts.len() {
            assert!(cuts[i] > cuts[i - 1] && cuts[i] < 10000);
        }
        assert!((ts::beats_envelope_seconds(0.0) - 0.0155).abs() < 1e-9);
        assert!((ts::beats_envelope_seconds(50.0) - 0.0980).abs() < 1e-9);
        assert_eq!(ts::beats_envelope_gain(100.0, 1000, 44100.0), 1.0);
        assert!(ts::beats_envelope_gain(0.0, 1000, 44100.0) < 0.5);
        assert_eq!(ts::beats_envelope_gain_classic(100.0, 10, 100), 1.0);
        assert!(ts::beats_envelope_gain_classic(0.0, 10, 100) < 0.5);
    }

    #[test]
    fn detect_attacks_finds_clicks() {
        let rate = 44100.0;
        let mut x = vec![0.0f32; rate as usize];
        for at in [4410usize, 22050] {
            for i in 0..2000 {
                x[at + i] += 0.8 * (-(i as f32) / 300.0).exp() * (0.3 * i as f32).sin();
            }
        }
        let found = ts::detect_attacks(&x, rate, 6.0);
        assert!(found.iter().any(|&f| (f - 4410).abs() < 300));
        assert!(found.iter().any(|&f| (f - 22050).abs() < 300));
    }

    #[test]
    fn options_key_follows_the_settings() {
        let d = ts::StretchOptions::default();
        assert_eq!(ts::stretch_options_key(&d, ts::StretchMethod::General), "");
        let classic = ts::StretchOptions { modes: ts::WarpModeSettings { beats_law: 0, ..Default::default() }, ..Default::default() };
        assert_eq!(ts::stretch_options_key(&classic, ts::StretchMethod::Beats), "|classic");
        let tones = ts::StretchOptions { modes: ts::WarpModeSettings { tones_grain: 50.0, ..Default::default() }, ..Default::default() };
        assert!(ts::stretch_options_key(&tones, ts::StretchMethod::Tones).starts_with("|tg"));
        let tex = ts::StretchOptions { modes: ts::WarpModeSettings { texture_grain: 40.0, texture_flux: 10.0, ..Default::default() }, ..Default::default() };
        assert_eq!(ts::stretch_options_key(&tex, ts::StretchMethod::Texture), "|gx40f10");
        let pro = ts::StretchOptions { modes: ts::WarpModeSettings { complex_pro: true, ..Default::default() }, ..Default::default() };
        assert!(ts::stretch_options_key(&pro, ts::StretchMethod::Complex).starts_with("|pro"));
    }

    #[test]
    fn cancel_scope_cancels_a_stretch() {
        let rate = 44100.0;
        let x = sine(440.0, 0.2, rate);
        let flag = AtomicBool::new(false);
        {
            let _scope = ts::CancelScope::new(&flag);
            assert!(ts::time_stretch(&sample(&x, rate), 1.2, ts::StretchMethod::General, 0.0, &Default::default()).is_some());
            flag.store(true, Ordering::Relaxed);
            assert!(ts::cancelled());
            assert!(ts::time_stretch(&sample(&x, rate), 1.2, ts::StretchMethod::General, 0.0, &Default::default()).is_none());
        }
        assert!(!ts::cancelled());
    }

    #[test]
    fn voice_pitch_shifter_latency() {
        let mut v = ts::VoicePitchShifter::new();
        assert!(!v.ready());
        assert_eq!(v.prime_length(2.0), 0);
        v.allocate(44100.0, ts::StretchMethod::General);
        assert!(v.ready());
        assert!(v.output_latency() >= 0);
        let a = v.prime_length(1.0);
        let b = v.prime_length(0.5);
        assert!(a > 0 && b >= a);
        assert_eq!(v.max_prime_length(), v.prime_length(ts::VoicePitchShifter::MIN_FACTOR));
        // a silent prime and process run
        let silence = vec![0.0f32; v.max_prime_length() as usize + 16];
        v.start(&silence, &silence, v.max_prime_length());
        let mut l = vec![0.0f32; 128];
        let mut r = vec![0.0f32; 128];
        v.process(&silence, &silence, 128, &mut l, &mut r, 128);
    }

    /// The parity measurement recorded in PORTING_STATUS.md: the pitch error of the port's stretch, in cents.
    #[test]
    fn stretch_parity_pitch_error() {
        let rate = 44100.0;
        let x = sine(440.0, 0.5, rate);
        let out = ts::time_stretch(&sample(&x, rate), 1.5, ts::StretchMethod::General, 0.0, &Default::default()).unwrap();
        let f = peak_freq(&out.left, rate, 300.0, 600.0);
        let cents = 1200.0 * (f / 440.0).log2();
        assert!(cents.abs() < 30.0, "{f} Hz = {cents} cents");
    }
}

// ---------------------------------------------------------------- ShifterStock (TimeStretch.cpp)

// ---------------------------------------------------------------- Performance.cpp (tests/PerfMode165Tests.inc)

mod performance_tests {
    use crate::performance as perf;
    use lynx_core::song::links::{Motion, Sync, TrackPerformance};
    use lynx_core::song::pattern::Pattern;
    use lynx_core::song::project::PlayMode;
    use lynx_core::song::{ChannelDef, Clip, Marker, Note, PlaylistTrack, Song, PPQ};

    fn zone_song() -> Song {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.channels.resize(1, ChannelDef::default());
        for p in 0..3 {
            let mut pattern = Pattern::default();
            pattern.name = format!("P{p}");
            let n = Note { key: 60 + 2 * p, length: PPQ / 2, ..Default::default() };
            pattern.notes.push(n);
            pattern.length_ticks = 4 * PPQ;
            s.patterns.push(pattern);
        }
        for k in 0..3 {
            s.playlist.push(Clip { pattern: k, track: 0, start: k as i64 * 4 * PPQ, length: 4 * PPQ, ..Default::default() });
        }
        s.playlist.push(Clip { pattern: 0, track: 1, start: 16 * PPQ, length: 4 * PPQ, ..Default::default() });
        s.add_marker(Marker { tick: 16 * PPQ, action: Marker::SONG_START, ..Default::default() });
        s.mode = PlayMode::Song;
        s.performance_mode = true;
        s.playlist_tracks.resize(2, PlaylistTrack::default());
        s
    }

    struct Run {
        song: Song,
        zone: Vec<i32>,
        live: perf::Live,
        player: perf::Player,
        clock: f64,
    }
    const BLOCK: f64 = 120.0;

    impl Run {
        fn new(song: Song) -> Self {
            let zone = perf::zone_clips(&song);
            Self { song, zone, live: perf::Live::default(), player: perf::Player::default(), clock: 0.0 }
        }
        fn command(&self, kind: perf::CommandType, track: i32, clip_start: i64) {
            self.live.commands.push(perf::Command { kind, track, clip_start, ..Default::default() });
        }
        fn run_to(&mut self, until: f64) {
            while self.clock < until - 1.0e-9 {
                let clock = self.clock;
                self.player.process(&self.song, &self.zone, Some(&mut self.live), clock, clock, BLOCK, true);
                self.clock += BLOCK;
            }
        }
        fn playing(&self, track: i32) -> i64 {
            self.player.playing_on(track)
        }
    }

    #[test]
    fn zone_from_start_marker() {
        let s = zone_song();
        assert_eq!(s.performance_zone_end(), 16 * PPQ);
        assert_eq!(perf::zone_clips(&s).len(), 3);
    }

    #[test]
    fn trigger_sync_tolerant_and_queue() {
        // FL defaults: 4 beats, tolerant. 600 ticks in: past the tolerance (1/8 of 4 beats = 480)
        let mut r = Run::new(zone_song());
        r.run_to(600.0);
        r.command(perf::CommandType::Press, 0, 4 * PPQ);
        r.run_to(720.0);
        assert_eq!(r.playing(0), -1); // waits for the next 4-beat point
        assert_eq!(r.live.tracks[0].pending.load(std::sync::atomic::Ordering::Relaxed), 4 * PPQ);
        r.run_to(4.0 * PPQ as f64 + 120.0);
        assert_eq!(r.playing(0), 4 * PPQ);

        // a quarter beat late: tolerated, starts now, a quarter beat into the clip
        let mut r = Run::new(zone_song());
        r.run_to(4.0 * PPQ as f64 + 240.0);
        r.command(perf::CommandType::Press, 0, 0);
        r.run_to(4.0 * PPQ as f64 + 360.0);
        assert_eq!(r.playing(0), 0);
        assert!((r.live.tracks[0].progress() - 240.0 / (4 * PPQ) as f32).abs() < 0.01);

        // not tolerant: the next grid point
        let mut s = zone_song();
        s.playlist_tracks[0].performance.tolerant = false;
        let mut r = Run::new(s);
        r.run_to(4.0 * PPQ as f64 + 240.0);
        r.command(perf::CommandType::Press, 0, 0);
        r.run_to(4.0 * PPQ as f64 + 360.0);
        assert_eq!(r.playing(0), -1);
        r.run_to(8.0 * PPQ as f64 + 120.0);
        assert_eq!(r.playing(0), 0);

        // queue: after the playing clip's pass
        let mut s = zone_song();
        s.playlist_tracks[0].performance.trigger_sync = Sync::Off;
        s.playlist_tracks[0].performance.queue = true;
        let mut r = Run::new(s);
        r.command(perf::CommandType::Press, 0, 0);
        r.run_to(240.0);
        assert_eq!(r.playing(0), 0);
        r.command(perf::CommandType::Press, 0, 8 * PPQ);
        r.run_to(2.0 * PPQ as f64);
        assert_eq!(r.playing(0), 0);
        r.run_to(4.0 * PPQ as f64 + 120.0);
        assert_eq!(r.playing(0), 8 * PPQ);
    }

    #[test]
    fn motions() {
        fn with(motion: Motion) -> Song {
            let mut s = zone_song();
            s.playlist_tracks[0].performance.motion = motion;
            s.playlist_tracks[0].performance.trigger_sync = Sync::Off;
            s
        }
        let mut r = Run::new(with(Motion::Stay));
        r.command(perf::CommandType::Press, 0, 0);
        r.run_to(13.0 * PPQ as f64);
        assert_eq!(r.playing(0), 0); // loops on

        let mut r = Run::new(with(Motion::OneShot));
        r.command(perf::CommandType::Press, 0, 0);
        r.run_to(2.0 * PPQ as f64);
        assert_eq!(r.playing(0), 0);
        r.run_to(5.0 * PPQ as f64);
        assert_eq!(r.playing(0), -1); // once

        let mut r = Run::new(with(Motion::MarchWrap));
        r.command(perf::CommandType::Press, 0, 0);
        r.run_to(5.0 * PPQ as f64);
        assert_eq!(r.playing(0), 4 * PPQ);
        r.run_to(9.0 * PPQ as f64);
        assert_eq!(r.playing(0), 8 * PPQ);
        r.run_to(13.0 * PPQ as f64);
        assert_eq!(r.playing(0), 0); // wraps to the first

        let mut r = Run::new(with(Motion::MarchStay));
        r.command(perf::CommandType::Press, 0, 8 * PPQ);
        r.run_to(9.0 * PPQ as f64);
        assert_eq!(r.playing(0), 8 * PPQ); // the last one stays

        let mut r = Run::new(with(Motion::MarchStop));
        r.command(perf::CommandType::Press, 0, 4 * PPQ);
        r.run_to(5.0 * PPQ as f64);
        assert_eq!(r.playing(0), 8 * PPQ);
        r.run_to(9.0 * PPQ as f64);
        assert_eq!(r.playing(0), -1); // stops after the last
    }

    #[test]
    fn prepare_for_performance_macro() {
        // 16 one-bar columns before the song, the Start marker where it begins
        let mut s = zone_song();
        s.performance_mode = false;
        for m in s.markers() {
            m.action = 0; // (no Start yet)
        }
        let first_clip = s.playlist[0].start;
        crate::performance::prepare_for_performance(&mut s, 16, 4 * PPQ);
        assert!(s.performance_mode && s.mode == PlayMode::Song);
        assert_eq!(s.performance_zone_end(), 64 * PPQ);
        assert_eq!(s.playlist[0].start, first_clip + 64 * PPQ);
        let columns = s
            .markers_ref()
            .iter()
            .filter(|m| m.tick < 64 * PPQ && m.tick % (4 * PPQ) == 0 && m.action == 0)
            .count();
        assert_eq!(columns, 16);
        assert!(crate::performance::zone_clips(&s).is_empty()); // the song's clips moved after the Start marker
    }
}


// ---------------------------------------------------------------- TakeRecording.cpp (tests/Rec163Tests.inc)

mod take_recording_tests {
    use crate::take_recording as takes;

    fn clip_audio_start(start: i64, offset: i64, fraction: f32) -> f64 {
        start as f64 - (offset as f64 + fraction as f64)
    }

    fn temp_path(name: &str) -> String {
        let mut p = std::env::temp_dir();
        p.push(format!("lynx_rec163_{}_{}", std::process::id(), name));
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn latency_total() {
        let mut l = takes::Latency { driver_input: 100, driver_output: 200, measured: -1, ..Default::default() };
        assert!(l.round_trip() == 300 && l.total() == 300);
        l.manual = -12;
        l.pdc = 64;
        assert_eq!(l.total(), 300 - 12 + 64);
        l.measured = 517; // a measured round trip replaces the driver's figures
        assert!(l.round_trip() == 517 && l.total() == 517 - 12 + 64);
        assert_eq!(takes::setup_key("ASIO", "SSL 2", "SSL 2", 48000.0, 128), "ASIO|SSL 2|SSL 2|48000|128");
    }

    #[test]
    fn placement_is_sample_accurate() {
        // 120 bpm, 48 kHz: 960 ticks per 24000 samples
        let tps = 960.0 / 24000.0;
        let p = takes::place(1000.0, 100.0, tps, 240); // 240 samples = 9.6 ticks earlier
        assert!((p.exact_start - 990.4).abs() < 1e-9);
        assert!(p.start == 991 && p.offset == 1);
        assert!((p.offset_fraction as f64 - (-0.4)).abs() < 1e-6);
        assert!((clip_audio_start(p.start, p.offset, p.offset_fraction) - 990.4).abs() < 1e-6);
        assert_eq!(p.length, 99); // ends at 1090.4: whole ticks only

        // the take starts before the song: the clip starts at 0 and skips what came before
        let early = takes::place(2.0, 500.0, tps, 480);
        assert!(early.start == 0);
        assert!((early.offset as f64 + early.offset_fraction as f64 - 17.2).abs() < 1e-5);

        // no audio, no clip
        assert!(!takes::place(10.0, 0.0, tps, 0).valid());

        // any position, tempo and latency: the clip's audio lines up with the song to well under a sample
        let mut worst = 0.0f64;
        let mut seed = 163u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 11) as f64) / ((1u64 << 53) as f64)
        };
        for i in 0..2000 {
            let rate = if i % 2 == 0 { 48000.0 } else { 44100.0 };
            let t = (40.0 + next() * 200.0) * 960.0 / (60.0 * rate);
            let q = takes::place(next() * 2.0e6, 1.0 + next() * 5.0e5, t, (next() * 20000.0) as i32);
            if !q.valid() {
                continue;
            }
            let audio = 0.0f64.max(q.exact_start);
            worst = worst.max(
                (clip_audio_start(q.start, q.offset, q.offset_fraction) - q.exact_start.min(audio)).abs() / t,
            );
            assert!(q.offset_fraction >= -0.5 && q.offset_fraction <= 0.5);
            assert!((q.start + q.length) as f64 <= q.exact_start + q.ticks + 1e-6);
        }
        assert!(worst < 0.01); // in samples
    }

    #[test]
    fn punch_parts_keep_alignment() {
        let p = takes::place(1000.25, 4000.0, 0.04, 0);
        let parts = takes::punch(&p, &[takes::PunchRange { start: 2000, end: 3000 }, takes::PunchRange { start: 4500, end: 9000 }]);
        assert_eq!(parts.len(), 2);
        assert!(parts[0].start == 2000 && parts[0].length == 1000);
        assert!(parts[1].start == 4500 && parts[1].length == 5000 - 4500);
        for part in &parts {
            assert!((clip_audio_start(part.start, part.offset, part.offset_fraction) - 1000.25).abs() < 1e-5);
        }
        assert_eq!(takes::punch(&p, &[]).len(), 1);
        assert!(takes::punch(&p, &[takes::PunchRange { start: 0, end: 900 }]).is_empty());
    }

    #[test]
    fn loop_passes() {
        // loop [1000, 2000), recording from the loop start for 2.5 passes, no latency
        let a = takes::loop_passes(&takes::place(1000.0, 2500.0, 0.04, 0), 1000, 2000, 0, vec![]);
        assert_eq!(a.len(), 3);
        assert!(a[0].start == 1000 && a[0].length == 1000 && a[0].offset == 0);
        assert!(a[1].start == 1000 && a[1].length == 1000 && a[1].offset == 1000);
        assert!(a[2].start == 1000 && a[2].length == 500 && a[2].offset == 2000);

        // latency of 10 ticks (250 samples): every pass's audio is 10 ticks later in the file
        let b = takes::loop_passes(&takes::place(1000.0, 2500.0, 0.04, 250), 1000, 2000, 0, vec![]);
        assert_eq!(b.len(), 3);
        assert!(b[0].start == 1000 && b[0].offset == 10 && b[0].length == 1000);
        assert!(b[1].start == 1000 && b[1].offset == 1010 && b[1].length == 1000);
        assert!(b[2].start == 1000 && b[2].offset == 2010 && b[2].length == 490);

        // a pre-roll before the loop is not part of the first pass; a short last pass is dropped
        let c = takes::loop_passes(&takes::place(500.0, 2520.0, 0.04, 0), 1000, 2000, 100, vec![]);
        assert_eq!(c.len(), 2);
        assert!(c[0].start == 1000 && c[0].offset == 500 && c[1].offset == 1500);

        // the passes follow the transport's real wraps
        let tps = 0.0371f64;
        let samples_per_pass = (1000.0 / tps).ceil();
        let wraps = vec![samples_per_pass * tps, 2.0 * samples_per_pass * tps];
        let e = takes::loop_passes(&takes::place(1000.0, 2900.0, tps, 77), 1000, 2000, 0, wraps.clone());
        assert_eq!(e.len(), 3);
        for k in 1..e.len() {
            assert!((e[k].offset as f64 + e[k].offset_fraction as f64 - (77.0 * tps + wraps[k - 1])).abs() < 1e-6);
        }
    }

    #[test]
    fn wav_round_trip_and_repair() {
        let path = temp_path("take.wav");
        let mut w = takes::WavTakeWriter::new();
        assert!(w.open(&path, 48000.0, 2, takes::SampleFormat::Pcm24, 1.0, 5.0, 0.0));
        let l: Vec<f32> = (0..6).map(|i| i as f32 / 8.0).collect();
        let r: Vec<f32> = (0..6).map(|i| -(i as f32) / 8.0).collect();
        assert!(w.write(&[&l, &r], 6));
        assert_eq!(w.frames(), 6);
        assert!(w.close());
        let mut back = Vec::new();
        let mut rate = 0.0;
        assert!(takes::read_wav(&path, &mut back, Some(&mut rate)));
        assert_eq!(rate, 48000.0);
        assert!(back.len() == 2 && back[0].len() == 6);
        for i in 0..6 {
            assert!((back[0][i] - l[i]).abs() < 1e-6);
            assert!((back[1][i] - r[i]).abs() < 1e-6);
        }

        // a crash leaves the header at its open length: repair reads the file's size
        let path = temp_path("crash.wav");
        let mut w = takes::WavTakeWriter::new();
        assert!(w.open(&path, 44100.0, 2, takes::SampleFormat::Float32, 1.0, 5.0, 0.0));
        let frames = 12000;
        let l = vec![0.25f32; frames];
        let r = vec![-0.25f32; frames];
        assert!(w.write(&[&l, &r], frames));
        w.abandon();
        let mut got = 0;
        let mut changed = false;
        assert!(takes::repair_wav(&path, Some(&mut got), Some(&mut changed)));
        assert!(changed && got == frames as i64);
        let mut after = Vec::new();
        assert!(takes::read_wav(&path, &mut after, None));
        assert!(after.len() == 2 && after[0].len() == frames);
        assert!((after[1][frames - 1] + 0.25).abs() < 1e-6);
        let mut got = 0;
        let mut changed = true;
        assert!(takes::repair_wav(&path, Some(&mut got), Some(&mut changed)));
        assert!(!changed); // a good file stays as it is
        assert!(!takes::repair_wav(&temp_path("missing.wav"), None, None));
    }

    #[test]
    fn journal_names_and_room() {
        let j = takes::Journal {
            wav: "/rec/a.wav".into(),
            first_tick: 1234.5,
            ticks_per_sample: 0.04,
            sample_rate: 48000.0,
            latency: 77,
            insert: 3,
            playlist_track: 5,
            project: "/x.lynx".into(),
        };
        let mut k = takes::Journal::default();
        assert!(takes::parse_journal(&takes::journal_text(&j), &mut k));
        assert_eq!(k, j);
        assert_eq!(takes::take_name("Bass DI", 3), "Bass DI_Take3");
        assert_eq!(takes::take_name("", 1), "Audio_Take1");
        assert_eq!(takes::take_name("Gtr: L/R?", 2), "Gtr_ L_R__Take2");
        assert_eq!(takes::take_name("Vox. ", 0), "Vox_Take1");
        assert!((takes::minutes_left(1_000_000_000, 48000.0, 2, takes::SampleFormat::Pcm24) - 57.87).abs() < 0.01);
        assert_eq!(takes::minutes_left(-5, 48000.0, 2, takes::SampleFormat::Float32), 0.0);
        assert_eq!(takes::bytes_per_sample(takes::SampleFormat::Pcm16), 2);
    }
}


// ---------------------------------------------------------------- TakeStream (tests/Rec163Tests.inc)

mod take_stream_tests {
    use crate::take_recording::TakeStream;

    #[test]
    fn keeps_the_timeline() {
        // a counter pushed in random block sizes and pulled in random chunks comes out exactly
        let s = TakeStream::new(2, 1 << 16);
        let mut seed = 1u64;
        let mut next = |lo: usize, hi: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            lo + (((seed >> 33) as usize) % (hi - lo + 1))
        };
        let (mut l, mut r) = (vec![0f32; 1024], vec![0f32; 1024]);
        let (mut ol, mut or) = (vec![0f32; 1024], vec![0f32; 1024]);
        let (mut pushed, mut pulled) = (0i64, 0i64);
        let mut exact = true;
        while pushed < 400000 {
            let n = next(1, 700);
            for i in 0..n {
                l[i] = ((pushed + i as i64) % 1000000) as f32;
                r[i] = -l[i];
            }
            s.push(&[&l, &r], n);
            pushed += n as i64;
            let chunk = next(1, 900);
            let got = s.pull(&mut [&mut ol, &mut or], chunk);
            for i in 0..got {
                exact = exact
                    && ol[i] == ((pulled + i as i64) % 1000000) as f32
                    && or[i] == -ol[i];
            }
            pulled += got as i64;
        }
        loop {
            let got = s.pull(&mut [&mut ol, &mut or], 1024);
            if got == 0 {
                break;
            }
            for i in 0..got {
                exact = exact && ol[i] == ((pulled + i as i64) % 1000000) as f32;
            }
            pulled += got as i64;
        }
        assert!(exact && pulled == pushed && s.lost_frames() == 0 && s.empty());
    }

    #[test]
    fn a_stalled_writer_leaves_silence_in_place() {
        let s = TakeStream::new(1, 1024);
        let mut x = vec![0f32; 256];
        let mut pushed = 0i64;
        let mut push_block = |s: &TakeStream, x: &mut [f32], pushed: &mut i64| {
            for i in 0..256 {
                x[i] = (*pushed + i as i64 + 1) as f32;
            }
            s.push(&[x], 256);
            *pushed += 256;
        };
        for _ in 0..10 {
            // 2560 frames into 1024: 1536 lost
            push_block(&s, &mut x, &mut pushed);
        }
        assert_eq!(s.lost_frames(), 1536);
        let mut out = vec![0f32; 5000];
        let mut got = s.pull(&mut [&mut out], 5000);
        for _ in 0..4 {
            // the writer is back
            push_block(&s, &mut x, &mut pushed);
        }
        s.finish();
        loop {
            let g = s.pull(&mut [&mut out[got..]], 5000 - got);
            if g == 0 {
                break;
            }
            got += g;
        }
        assert_eq!(got as i64, pushed);
        for i in 0..got {
            let v = out[i];
            let expected = (i + 1) as f32;
            let in_gap = (1024..2560).contains(&i);
            assert_eq!(v, if in_gap { 0.0 } else { expected }, "at {i}");
        }
    }

    #[test]
    fn frames_lost_at_the_end_count() {
        let s = TakeStream::new(1, 1024);
        let x = vec![1.0f32; 2048];
        s.push(&[&x], 2048);
        s.finish();
        let mut out = vec![0f32; 4096];
        let mut got = 0usize;
        loop {
            let g = s.pull(&mut [&mut out[got..]], 4096 - got);
            if g == 0 {
                break;
            }
            got += g;
        }
        assert_eq!(got, 2048);
        assert_eq!(out[1023], 1.0);
        assert_eq!(out[1024], 0.0);
        assert!(s.empty());
    }
}


// ---------------------------------------------------------------- Recorder.cpp (tests/Rec170d, Rec177d)

mod recorder_tests {
    use crate::recorder as rec;
    use lynx_core::song::project::PlayMode;
    use lynx_core::song::pattern::Pattern;
    use lynx_core::song::{ChannelDef, Clip, ClipKind, Song, PPQ};

    const BAR: f64 = 4.0 * PPQ as f64;

    fn empty_song(mode: PlayMode) -> Song {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.mode = mode;
        s.patterns.clear();
        s.patterns.push(Pattern::default());
        s.playlist.clear();
        s.current_pattern = 0;
        s.channels.push(ChannelDef::default());
        s
    }

    fn find(p: &Pattern, key: i32) -> Option<&lynx_core::song::Note> {
        p.notes.iter().find(|n| n.key == key)
    }

    #[test]
    fn live_clock_uses_the_event_time_and_the_output_latency() {
        // 120 bpm at 48 kHz: 1.92 ticks a millisecond
        let c = rec::LiveClock { tick: 7680.0, time_ms: 10000.0, ticks_per_ms: 960.0 * 2.0 / 1000.0, running: true };
        // an event stamped 5 ms after the block, 16 ms of output latency: heard 11 ms before the clock's position
        assert!((rec::live_tick_at(&c, 10005.0, 16.0) - (7680.0 - 11.0 * 1.92)).abs() < 1e-9);
        assert!((rec::live_tick_at(&c, 10005.0, 0.0) - (7680.0 + 5.0 * 1.92)).abs() < 1e-9);
        assert!((rec::live_tick_at(&c, 9998.0, 0.0) - (7680.0 - 2.0 * 1.92)).abs() < 1e-9);
        assert!((rec::live_tick_at(&c, 99999.0, 0.0) - (7680.0 + 250.0 * 1.92)).abs() < 1e-9);
        let stopped = rec::LiveClock { running: false, ..c };
        assert_eq!(rec::live_tick_at(&stopped, 10500.0, 16.0), 7680.0);
    }

    #[test]
    fn count_in_catch_rules() {
        let mut c = rec::CountInCatch { start: 7680, window: PPQ / 4, song_mode: true, ..Default::default() };
        let mut on = rec::RecordedEvent { tick: 7600.0, key: 60, velocity: 0.8, on: true, ..Default::default() };
        assert!(rec::catch_early_note(&mut on, &mut c) && on.tick == 7680.0); // a hair early: onto the start
        let mut off = rec::RecordedEvent { tick: 7650.0, key: 60, on: false, ..Default::default() };
        assert!(rec::catch_early_note(&mut off, &mut c) && off.tick == 7730.0); // released before the start: its played length
        let mut held = rec::RecordedEvent { tick: 7590.0, key: 64, velocity: 0.8, on: true, ..Default::default() };
        let mut held_off = rec::RecordedEvent { tick: 8000.0, key: 64, on: false, ..Default::default() };
        assert!(rec::catch_early_note(&mut held, &mut c) && held.tick == 7680.0);
        assert!(rec::catch_early_note(&mut held_off, &mut c) && held_off.tick == 8000.0); // released after the start
        let mut early = rec::RecordedEvent { tick: 4800.0, key: 62, velocity: 0.8, on: true, ..Default::default() };
        assert!(rec::catch_early_note(&mut early, &mut c) && early.tick == 4800.0);
        let mut late = rec::RecordedEvent { tick: 9000.0, key: 65, velocity: 0.8, on: true, ..Default::default() };
        assert!(rec::catch_early_note(&mut late, &mut c) && late.tick == 9000.0);

        // the song start: nothing before it
        let mut z = rec::CountInCatch { start: 0, window: PPQ / 4, ..Default::default() };
        let mut before = rec::RecordedEvent { tick: -1000.0, key: 60, velocity: 0.8, on: true, ..Default::default() };
        assert!(!rec::catch_early_note(&mut before, &mut z));
        let mut hair = rec::RecordedEvent { tick: -100.0, key: 60, velocity: 0.8, on: true, ..Default::default() };
        assert!(rec::catch_early_note(&mut hair, &mut z) && hair.tick == 0.0);

        // pattern mode: the count-in is the loop's previous pass
        let mut p = rec::CountInCatch { start: 0, window: PPQ / 4, song_mode: false, wrap: rec::count_in_wrap(3840, 3840), ..Default::default() };
        assert!(p.wrap == 3840 && rec::count_in_wrap(7680, 3840) == 7680 && rec::count_in_wrap(3840, 7680) == 7680);
        let mut beat4 = rec::RecordedEvent { tick: -960.0, key: 67, velocity: 0.8, on: true, ..Default::default() };
        let mut beat4_off = rec::RecordedEvent { tick: -500.0, key: 67, on: false, ..Default::default() };
        assert!(rec::catch_early_note(&mut beat4, &mut p) && beat4.tick == 2880.0);
        assert!(rec::catch_early_note(&mut beat4_off, &mut p) && beat4_off.tick == 3340.0);
        let mut over = rec::RecordedEvent { tick: -960.0, key: 69, velocity: 0.8, on: true, ..Default::default() };
        let mut over_off = rec::RecordedEvent { tick: 500.0, key: 69, on: false, ..Default::default() };
        assert!(rec::catch_early_note(&mut over, &mut p));
        assert!(rec::catch_early_note(&mut over_off, &mut p) && over_off.tick == 3840.0);

        // no count-in: nothing changes
        let mut none = rec::CountInCatch::default();
        let mut any = rec::RecordedEvent { tick: -5.0, key: 60, velocity: 0.8, on: true, ..Default::default() };
        assert!(rec::catch_early_note(&mut any, &mut none) && any.tick == -5.0);
    }

    #[test]
    fn preview_shows_held_notes_without_changing_the_take() {
        let song = empty_song(PlayMode::Pattern);
        let mut r = rec::NoteRecorder::default();
        r.begin(song.patterns[0].effective_length(song.meter()));
        assert!(r.preview(&song, 0.0).notes.is_empty());
        r.add(&song, &rec::RecordedEvent { tick: 240.0, key: 60, velocity: 0.8, on: true, ..Default::default() });
        r.add(&song, &rec::RecordedEvent { tick: 480.0, key: 64, velocity: 0.5, on: true, ..Default::default() });
        let p = r.preview(&song, 960.0);
        assert_eq!(p.notes.len(), 2);
        for n in &p.notes {
            if n.key == 60 {
                assert!(n.start == 240 && n.length == 720 && (n.velocity - 0.8).abs() < 1e-6);
            } else {
                assert!(n.key == 64 && n.start == 480 && n.length == 480);
            }
        }
        // nothing finished yet: the preview does not commit anything
        assert!(r.take_finished().is_empty());
        // released: the finished note is the one the preview showed
        r.add(&song, &rec::RecordedEvent { tick: 960.0, key: 60, on: false, ..Default::default() });
        let done = r.take_finished();
        assert!(done.len() == 1 && done[0].start == 240 && done[0].length == 720);
        let p = r.preview(&song, 1200.0);
        assert!(p.notes.len() == 1 && p.notes[0].key == 64 && p.notes[0].length == 720);
        // a note-on stamped a hair after the UI's "now": its minimum length, never negative
        r.add(&song, &rec::RecordedEvent { tick: 1300.0, key: 67, velocity: 0.8, on: true, ..Default::default() });
        for n in &r.preview(&song, 1250.0).notes {
            assert!(n.length > 0);
        }
    }

    #[test]
    fn preview_song_mode_origin_and_reach() {
        let song = empty_song(PlayMode::Song);
        let mut r = rec::NoteRecorder::default();
        r.begin(song.patterns[0].effective_length(song.meter()));
        r.set_linear(true);
        // the first note held in bar 3: the take's origin is that bar, no clip yet
        r.add(&song, &rec::RecordedEvent { tick: 2.0 * BAR + 100.0, key: 60, velocity: 0.8, on: true, ..Default::default() });
        let p = r.preview(&song, 3.0 * BAR + 100.0);
        assert_eq!(p.origin, (2.0 * BAR) as i64);
        assert!(!p.from_clip);
        assert!(p.notes.len() == 1 && p.notes[0].start == 100 && p.notes[0].length == BAR as i64);
        assert_eq!(p.reach, p.origin + 100);
        assert_eq!(r.song_origin(), (2.0 * BAR) as i64);
        assert_eq!(rec::pattern_clip_track(&song, p.origin), 0);
    }

    #[test]
    fn place_pattern_clip_uses_the_shared_track_rule() {
        let mut song = empty_song(PlayMode::Song);
        song.playlist.push(Clip {
            kind: ClipKind::Pattern,
            pattern: 0,
            track: 0,
            start: 0,
            length: BAR as i64,
            ..Default::default()
        });
        // a clip ending right at bar 2 keeps Track 1 busy from there: the take goes to Track 2
        assert_eq!(rec::pattern_clip_track(&song, BAR as i64), 1);
        assert!(rec::place_pattern_clip_at(&mut song, 0, BAR as i64));
        assert!(song.playlist[song.playlist.size() - 1].track == 1);
        assert_eq!(song.playlist[song.playlist.size() - 1].start, BAR as i64);
    }

    #[test]
    fn capture_midi_played_while_playing_lands_where_played() {
        let mut s = empty_song(PlayMode::Song);
        let mut log = Vec::new();
        // an old phrase (stopped), then a phrase played while the song played (bars 5-6), not recorded
        log.push(rec::ScoreEntry { start_ms: 1000.0, end_ms: 1200.0, key: 50, velocity: 0.7, start_tick: -1.0, ..Default::default() });
        let bar_ms = 2000.0; // 120 bpm
        for i in 0..4 {
            let ms = 60000.0 + i as f64 * bar_ms / 2.0;
            log.push(rec::ScoreEntry {
                start_ms: ms,
                end_ms: ms + 250.0,
                key: 60 + i,
                velocity: 0.8,
                start_tick: 4.0 * BAR + i as f64 * 2.0 * PPQ as f64,
                ..Default::default()
            });
        }
        let o = rec::CaptureOptions { now_ms: 70000.0, gap_ms: 4000.0, ..Default::default() };
        let r = rec::capture_midi(&mut s, &log, &o);
        assert!(r.notes == 4 && r.played);
        assert_eq!(r.newest_ms, 60000.0 + 3.0 * bar_ms / 2.0);
        let p = &s.patterns[0];
        assert_eq!(p.notes.size(), 4);
        assert!(find(p, 50).is_none());
        let clip = s.playlist.iter().find(|c| c.kind == ClipKind::Pattern && c.pattern == 0).cloned();
        assert_eq!(clip.map(|c| c.start), Some((4.0 * BAR) as i64)); // a clip where they were played
        for i in 0..4 {
            let n = find(p, 60 + i).expect("note");
            assert!(n.start == i as i64 * 2 * PPQ && n.length == PPQ / 2);
        }
        // captured once: the next capture finds nothing new
        let o = rec::CaptureOptions { after_ms: r.newest_ms, ..o };
        assert!(rec::capture_phrase(&s, &log, &o).is_empty());
    }

    #[test]
    fn capture_midi_while_stopped_keeps_the_timing_from_the_start() {
        let mut s = empty_song(PlayMode::Pattern);
        let log = vec![
            rec::ScoreEntry { start_ms: 1000.0, end_ms: 1100.0, key: 40, velocity: 0.5, start_tick: -1.0, ..Default::default() },
            rec::ScoreEntry { start_ms: 20000.0, end_ms: 20250.0, key: 60, velocity: 0.8, start_tick: -1.0, ..Default::default() },
            rec::ScoreEntry { start_ms: 20500.0, end_ms: 20750.0, key: 64, velocity: 0.8, start_tick: -1.0, ..Default::default() },
            rec::ScoreEntry { start_ms: 22000.0, end_ms: -1.0, key: 67, velocity: 0.8, start_tick: -1.0, ..Default::default() },
            rec::ScoreEntry { start_ms: 22100.0, end_ms: 22200.0, key: 72, velocity: 0.8, start_tick: -1.0, recorded: true, ..Default::default() },
        ];
        let o = rec::CaptureOptions { now_ms: 22500.0, gap_ms: 4000.0, ..Default::default() };
        let r = rec::capture_midi(&mut s, &log, &o);
        assert!(r.notes == 3 && !r.played);
        let p = &s.patterns[0];
        assert_eq!(p.notes.size(), 3);
        let n = find(p, 60).expect("60");
        assert!(n.start == 0 && n.length == PPQ / 2);
        assert_eq!(find(p, 64).unwrap().start, PPQ);
        let n = find(p, 67).expect("67");
        assert!(n.start == BAR as i64 && n.length == PPQ); // held: to now (500 ms)
        assert!(find(p, 40).is_none() && find(p, 72).is_none());

        // Song mode, stopped with the playhead in bar 3: from bar 3, a clip placed there
        let mut song = empty_song(PlayMode::Song);
        let o = rec::CaptureOptions { playhead: (2.0 * BAR + 500.0) as i64, ..o };
        let r2 = rec::capture_midi(&mut song, &log, &o);
        assert_eq!(r2.notes, 3);
        let clip = song.playlist.iter().find(|c| c.kind == ClipKind::Pattern && c.pattern == 0);
        assert_eq!(clip.map(|c| c.start), Some((2.0 * BAR) as i64));
        assert_eq!(find(&song.patterns[0], 64).unwrap().start, PPQ);

        // nothing played: nothing captured, nothing changed
        let mut quiet = empty_song(PlayMode::Pattern);
        assert!(rec::capture_midi(&mut quiet, &[], &o).notes == 0 && quiet.patterns[0].notes.is_empty());
    }
}


// ---------------------------------------------------------------- TakeRecording.cpp, Song-facing half (tests/InsRec190ub, Bugs190ir)

mod take_song_tests {
    use crate::take_recording as takes;
    use lynx_core::song::mixer::{MixerTrack, RecordSource};
    use lynx_core::song::values::MixerSend;
    use lynx_core::song::{PlaylistTrack, Song};

    #[test]
    fn tap_latency_is_the_tracks_input_alignment() {
        let plan = takes::PdcPlan { in_align: vec![300, 0, 72] };
        assert_eq!(takes::tap_latency(&plan, 0, true), 300);
        assert_eq!(takes::tap_latency(&plan, 1, true), 0);
        assert_eq!(takes::tap_latency(&plan, 2, true), 72);
        assert_eq!(takes::tap_latency(&plan, 2, false), 0); // Latency compensation off: not moved
        assert_eq!(takes::tap_latency(&plan, 3, true), 0); // (no such insert)
        assert_eq!(takes::tap_latency(&plan, -1, true), 0);
    }

    fn mixer(n: usize) -> Song {
        let mut s = Song::default();
        s.mixer.clear();
        for _ in 0..n {
            s.mixer.push(MixerTrack::default());
        }
        s
    }

    #[test]
    fn playback_insert_follows_the_take() {
        let mut s = mixer(4);
        assert_eq!(takes::playback_insert(&s, 0, RecordSource::PostEq), 0); // Master takes are Master's
        assert_eq!(takes::playback_insert(&s, 1, RecordSource::ExternalInput), 1);
        s.mixer[1].to_master = true;
        assert_eq!(takes::playback_insert(&s, 1, RecordSource::PostEq), 0);
        s.mixer[1].to_master = false;
        s.mixer[1].sends = vec![MixerSend { target: 3, ..Default::default() }, MixerSend { target: 2, ..Default::default() }];
        assert_eq!(takes::playback_insert(&s, 1, RecordSource::PostEq), 2); // the lowest route
        s.playlist_tracks.push(PlaylistTrack { mode: lynx_core::song::links::PlaylistTrackMode::Audio, mixer_track: 1, ..Default::default() });
        assert_eq!(takes::playback_insert(&s, 1, RecordSource::PostEq), 1); // a linked audio track
    }

    #[test]
    fn take_track_and_link() {
        let mut s = mixer(4);
        assert_eq!(takes::take_track(&s, 1, 0, 100), 0);
        assert_eq!(takes::take_track(&s, 1, 0, 100), 0); // no clips yet: still free
        takes::link_take_track(&mut s, 0, 1);
        assert!(s.playlist_tracks[0].mode == lynx_core::song::links::PlaylistTrackMode::Audio);
        assert_eq!(s.playlist_tracks[0].mixer_track, 1);
        assert_eq!(s.playlist_tracks[0].name, "Insert 1");
    }

    #[test]
    fn place_take_clips_makes_channels_and_clips() {
        let mut s = mixer(4);
        s.bpm = 120.0;
        let files = vec![takes::TakeFile { path: "/rec/a.wav".into(), name: "a".into(), insert: 2, recorded_on: 2 }];
        let parts = vec![takes::Part { start: 1000, length: 500, offset: 0, offset_fraction: 0.0 }];
        takes::place_take_clips(&mut s, &files, &parts, takes::TakeOptions::default());
        assert_eq!(s.channels.size(), 1);
        assert_eq!(s.channels[0].instrument, lynx_core::song::InstrumentKind::AudioClip);
        assert_eq!(s.channels[0].sample_path, "/rec/a.wav");
        assert_eq!(s.channels[0].sampler.declick_mode, takes::AUDIO_CLIP_DECLICK_MODE);
        assert_eq!(s.playlist.size(), 1);
        let c = &s.playlist[0];
        assert!(c.kind == lynx_core::song::ClipKind::Audio && c.channel == 0 && c.start == 1000 && c.length == 500);
        // no linked insert for the take's track: it stays as it was (no track header made)
    }
}


// ---------------------------------------------------------------- ClipLauncher.cpp, the model half (tests/ClipLauncher181aTests.inc)

mod clip_launcher_tests {
    use crate::clip_launcher as launcher;
    use lynx_core::song::project::{FollowKind, LaunchQuant};
    use lynx_core::song::{Clip, ClipKind, Meter, Song, PPQ};

    const BAR: i64 = 4 * PPQ;

    fn pattern_clip(pattern: i32) -> Clip {
        Clip { kind: ClipKind::Pattern, pattern, length: BAR, ..Default::default() }
    }

    #[test]
    fn model_slots_and_scenes() {
        let mut s = Song::default();
        assert!(s.clip_grid.is_none());
        assert!(launcher::set_clip(&mut s, 1, 2, pattern_clip(1)) >= 0);
        let grid = s.clip_grid.as_ref().unwrap();
        assert_eq!(grid.scenes.len(), 3); // scenes appear as far as the clip's row
        let c = launcher::clip_at(grid, 1, 2).expect("clip");
        assert!(c.pattern == 1 && c.track == 1 && c.start == 0);
        assert!(launcher::clip_at(grid, 1, 1).is_none());
        assert!(s.playlist.is_empty()); // nothing lands in the Playlist

        // replacing a slot keeps one clip there, its settings back to the defaults
        launcher::settings_at(s.clip_grid.as_mut().unwrap(), 1, 2).unwrap().legato = true;
        launcher::set_clip(&mut s, 1, 2, pattern_clip(2));
        let grid = s.clip_grid.as_ref().unwrap();
        assert_eq!(grid.clips.len(), 1);
        assert_eq!(launcher::clip_at(grid, 1, 2).unwrap().pattern, 2);
        assert!(!launcher::settings_at(s.clip_grid.as_mut().unwrap(), 1, 2).unwrap().legato);
        assert_eq!(s.clip_grid.as_ref().unwrap().slots.len(), 1); // the freed id is used again

        // only pattern and audio clips, only with a length
        let automation = Clip { kind: ClipKind::Automation, length: BAR, ..Default::default() };
        assert_eq!(launcher::set_clip(&mut s, 0, 0, automation), -1);
        assert_eq!(launcher::set_clip(&mut s, 0, 0, Clip { length: 0, ..pattern_clip(0) }), -1);
        assert_eq!(launcher::set_clip(&mut s, -1, 0, pattern_clip(0)), -1);
        assert_eq!(launcher::set_clip(&mut s, 0, launcher::MAX_SCENES, pattern_clip(0)), -1);

        // scenes move their clips; removing one takes its clips
        launcher::set_clip(&mut s, 0, 0, pattern_clip(0));
        assert_eq!(launcher::insert_scene(&mut s, 1), 1);
        assert!(launcher::clip_at(s.clip_grid.as_ref().unwrap(), 0, 0).is_some());
        assert!(launcher::clip_at(s.clip_grid.as_ref().unwrap(), 1, 3).is_some());
        assert!(launcher::remove_scene(&mut s, 3));
        assert!(launcher::clip_at(s.clip_grid.as_ref().unwrap(), 1, 3).is_none());
        assert_eq!(s.clip_grid.as_ref().unwrap().clips.len(), 1);
        while s.clip_grid.as_ref().unwrap().scenes.len() > 1 {
            assert!(launcher::remove_scene(&mut s, 0));
        }
        assert!(!launcher::remove_scene(&mut s, 0)); // a grid keeps one scene
        assert!(!launcher::clear_clip(&mut s, 0, 0) || s.clip_grid.as_ref().unwrap().clips.is_empty());
    }

    #[test]
    fn quantisation_lengths() {
        assert_eq!(launcher::quant_ticks(LaunchQuant::None, Meter::new(4, 4)), 0.0);
        assert_eq!(launcher::quant_ticks(LaunchQuant::Bars8, Meter::new(4, 4)), 32.0 * PPQ as f64);
        assert_eq!(launcher::quant_ticks(LaunchQuant::Bar, Meter::new(3, 4)), 3.0 * PPQ as f64); // a bar is the song's own
        assert!((launcher::quant_ticks(LaunchQuant::EighthTriplet, Meter::new(4, 4)) * 3.0 - PPQ as f64).abs() < 1.0e-9);
        assert_eq!(launcher::quant_ticks(LaunchQuant::ThirtySecond, Meter::new(4, 4)), PPQ as f64 / 8.0);
    }

    #[test]
    fn follow_groups_and_targets() {
        let mut s = Song::default();
        for scene in [0, 1, 2, 4] {
            launcher::set_clip(&mut s, 0, scene, pattern_clip(scene));
        }
        let g = s.clip_grid.as_ref().unwrap();
        let mut rows = [0i32; 8];
        assert!(launcher::follow_group(g, 0, 1, &mut rows) == 3 && rows[0] == 0 && rows[2] == 2);
        assert!(launcher::follow_group(g, 0, 4, &mut rows) == 1 && rows[0] == 4);
        assert_eq!(launcher::follow_group(g, 0, 3, &mut rows), 0);
        assert_eq!(launcher::follow_target(g, 0, 1, FollowKind::Next, 0, 0).scene, 2);
        assert_eq!(launcher::follow_target(g, 0, 2, FollowKind::Next, 0, 0).scene, 0);
        assert_eq!(launcher::follow_target(g, 0, 0, FollowKind::Previous, 0, 0).scene, 2);
        assert_eq!(launcher::follow_target(g, 0, 1, FollowKind::First, 0, 0).scene, 0);
        assert_eq!(launcher::follow_target(g, 0, 1, FollowKind::Last, 0, 0).scene, 2);
        assert_eq!(launcher::follow_target(g, 0, 1, FollowKind::PlayAgain, 0, 0).scene, 1);
        assert!(launcher::follow_target(g, 0, 1, FollowKind::Stop, 0, 0).stops);
        assert_eq!(launcher::follow_target(g, 0, 1, FollowKind::None, 0, 0).scene, -1);
        assert_eq!(launcher::follow_target(g, 0, 0, FollowKind::Jump, 4, 0).scene, 4);
        assert_eq!(launcher::follow_target(g, 0, 0, FollowKind::Jump, 3, 0).scene, -1);
        for k in 0..16u32 {
            assert_ne!(launcher::follow_target(g, 0, 1, FollowKind::Other, 0, k).scene, 1);
            assert!(launcher::follow_target(g, 0, 1, FollowKind::Any, 0, k).scene >= 0);
        }
        assert_eq!(launcher::follow_target(g, 0, 4, FollowKind::Other, 0, 5).scene, 4); // alone in its group
    }

    #[test]
    fn stop_buttons() {
        let mut s = Song::default();
        launcher::set_clip(&mut s, 0, 0, pattern_clip(0));
        launcher::set_clip(&mut s, 1, 0, pattern_clip(1));
        launcher::set_clip(&mut s, 2, 0, pattern_clip(2));
        launcher::set_clip(&mut s, 0, 1, pattern_clip(3));
        launcher::set_stop_button(&mut s, 1, 1, false); // the row leaves track 1 alone
        assert!(!launcher::has_stop_button(s.clip_grid.as_ref().unwrap(), 1, 1));
        assert!(launcher::has_stop_button(s.clip_grid.as_ref().unwrap(), 2, 1));
        assert!(launcher::clip_at(s.clip_grid.as_ref().unwrap(), 1, 1).is_none()); // it is not a clip
        launcher::set_stop_button(&mut s, 0, 0, false); // a filled slot has none to remove
        assert!(launcher::has_stop_button(s.clip_grid.as_ref().unwrap(), 0, 0));
        launcher::set_stop_button(&mut s, 1, 1, true);
        assert!(launcher::has_stop_button(s.clip_grid.as_ref().unwrap(), 1, 1));
    }
}


// ---------------------------------------------------------------- Scheduler.cpp foundations (tests/Voices190ej, Round190us)

mod scheduler_tests {
    use crate::scheduler as sched;
    use lynx_core::song::project::PlayMode;
    use lynx_core::song::Song;

    #[test]
    fn each_scheduled_note_gets_its_own_id() {
        let mut ledger = sched::ScheduledNotes::new();
        let tps = 0.01; // 100 samples a tick
        let mut ev = sched::EventBuffer::new();
        fn add(ev: &mut sched::EventBuffer, r#type: sched::NoteEventType, offset: i32, length: f32) {
            ev.add(sched::NoteEvent {
                r#type,
                channel: 0,
                key: 60,
                sample_offset: offset,
                length_ticks: length,
                ..Default::default()
            });
        }
        // block 1: C at 0 (8 ticks), D at 10 (2 ticks): two ids
        add(&mut ev, sched::NoteEventType::On, 0, 8.0);
        add(&mut ev, sched::NoteEventType::On, 10, 2.0);
        ledger.process(&mut ev, 100, tps);
        assert_eq!(ev.size(), 2);
        let c = ev.get(0).note_id;
        let d = ev.get(1).note_id;
        assert!(c != 0 && d != 0 && c != d);
        // block 3 (ticks 2-3): D's off (at tick 2.1) carries D's id, though C started first
        ev.clear();
        ledger.process(&mut ev, 100, tps);
        ev.clear();
        add(&mut ev, sched::NoteEventType::Off, 10, 0.0);
        ledger.process(&mut ev, 100, tps);
        assert!(ev.size() == 1 && ev.get(0).note_id == d);
        // ... and C's off, given by the ledger at its end (none came from the scheduler), C's
        let mut seen = 0;
        for _ in 0..8 {
            if seen != 0 {
                break;
            }
            ev.clear();
            ledger.process(&mut ev, 100, tps);
            for e in ev.as_slice() {
                if e.r#type == sched::NoteEventType::Off {
                    assert_eq!(e.note_id, c);
                    seen += 1;
                }
            }
        }
        assert_eq!(seen, 1);
        // the numbers go on after a stop: an "off" sent late never matches a new note's voice
        ledger.clear();
        ev.clear();
        add(&mut ev, sched::NoteEventType::On, 0, 1.0);
        ledger.process(&mut ev, 100, tps);
        assert!(ev.size() == 1 && ev.get(0).note_id != c && ev.get(0).note_id != d && ev.get(0).note_id != 0);
    }

    #[test]
    fn plugins_see_the_transport_that_plays() {
        let mut s = Song::default();
        s.mode = PlayMode::Song;
        let bar = s.bar_ticks();
        let song_length = 2 * bar;
        let tick = 5.0 * bar as f64; // past the song's end
        // an export (no HostRun): as it always was
        assert_eq!(sched::host_position_tick(&s, tick, song_length, sched::HostRun::default()), tick % song_length as f64);
        assert_eq!(sched::host_position_wrap(&s, song_length, sched::HostRun::default()).at, song_length as f64);
        let mut live = sched::HostRun { live: true, ..Default::default() };
        assert_eq!(sched::host_position_tick(&s, tick, song_length, live), tick % song_length as f64);
        live.runs_on = true;
        assert_eq!(sched::host_position_tick(&s, tick, song_length, live), tick);
        assert_eq!(sched::host_position_wrap(&s, song_length, live).at, 0.0);
        assert!(!sched::host_looping(&s, live));
        // a loop range with the switch off: live wraps at the song's end; an export keeps its old view
        s.loop_start = 0;
        s.loop_end = bar;
        s.loop_off = true;
        live.runs_on = false;
        assert_eq!(sched::host_position_wrap(&s, song_length, live).at, song_length as f64);
        assert!(!sched::host_looping(&s, live));
        assert_eq!(sched::host_position_wrap(&s, song_length, sched::HostRun::default()).at, 0.0);
        assert!(sched::host_looping(&s, sched::HostRun::default()));
        // the region looping: its points, unless a recording / bounce plays through it
        s.loop_off = false;
        assert!(sched::host_position_wrap(&s, song_length, live).at == bar as f64 && sched::host_looping(&s, live));
        live.no_loop_region = true;
        live.runs_on = true;
        assert!(sched::host_position_wrap(&s, song_length, live).at == 0.0 && !sched::host_looping(&s, live));
        // Pattern mode: unchanged
        s.mode = PlayMode::Pattern;
        let pattern_run = sched::HostRun { live: true, ..Default::default() };
        assert_eq!(
            sched::host_position_wrap(&s, song_length, pattern_run).at,
            sched::host_position_wrap(&s, song_length, sched::HostRun::default()).at
        );
    }

    #[test]
    fn playback_loop_is_the_loop_or_the_song() {
        let bar = 3840.0;
        assert_eq!(sched::playback_loop(true, 0.0, 0.0, 2.0 * bar, 0.0).end, 2.0 * bar);
        let l = sched::playback_loop(true, bar, 2.0 * bar, 2.0 * bar, 0.0);
        assert!(l.start == bar && l.end == 2.0 * bar);
        let l = sched::playback_loop(true, 0.0, 0.0, 2.0 * bar, bar);
        assert!(l.start == bar && l.end == 2.0 * bar); // Performance: from the Start marker
        assert!(!sched::playback_loop(false, 0.0, 0.0, 2.0 * bar, 0.0).active());
    }
}


// ---------------------------------------------------------------- ClipLauncher.cpp, the live half (tests/ClipLauncher181aTests.inc)

mod clip_launcher_live_tests {
    use crate::clip_launcher as launcher;
    use crate::scheduler::NoteEventType;
    use lynx_core::song::project::{LaunchQuant, PlayMode};
    use lynx_core::song::scheduler::{
        make_schedule_index, EventBuffer, NoteEvent, ScheduleIndex, ScheduledNotes,
    };
    use lynx_core::song::pattern::Pattern;
    use lynx_core::song::{ChannelDef, Clip, Note, PlaylistTrack, Song, PPQ};
    use std::sync::atomic::Ordering;

    const BAR: i64 = 4 * PPQ;

    fn pattern_song(note_length: i64) -> Song {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.channels.resize(2, ChannelDef::default());
        s.mode = PlayMode::Song;
        s.patterns.clear();
        for p in 0..4 {
            let mut pattern = Pattern::default();
            pattern.notes.push(Note { key: 60 + p, length: note_length, ..Default::default() });
            pattern.length_ticks = BAR;
            s.patterns.push(pattern);
        }
        s.playlist_tracks.resize(3, PlaylistTrack::default());
        s
    }

    fn pattern_clip(pattern: i32, length: i64) -> Clip {
        Clip { pattern, length, ..Default::default() }
    }

    #[derive(Clone, Copy, Debug)]
    struct Event {
        tick: f64,
        e: NoteEvent,
    }

    struct Run {
        song: Song,
        runtime: launcher::Runtime,
        index: launcher::GridIndex,
        schedule: ScheduleIndex,
        notes: ScheduledNotes,
        buffer: EventBuffer,
        events: Vec<Event>,
        tick: f64,
    }

    impl Run {
        const BLOCK: i32 = 256;
        const TPS: f64 = 1.6; // whole ticks would hide rounding

        fn new(mut song: Song) -> Self {
            for p in &mut song.patterns {
                p.notes.edit().sort_by_key(|n| n.start); // stable
            }
            let index = launcher::make_index(song.clip_grid.as_ref().unwrap());
            let schedule = make_schedule_index(&song);
            let mut runtime = launcher::Runtime::new();
            runtime.clock = 0.0;
            Self { song, runtime, index, schedule, notes: ScheduledNotes::new(), buffer: EventBuffer::new(), events: Vec::new(), tick: 0.0 }
        }

        fn command(&self, kind: launcher::CommandType, track: i32, scene: i32) {
            self.runtime.commands.push(launcher::Command { kind, track, scene, ..Default::default() });
        }
        fn launch(&self, track: i32, scene: i32) {
            self.command(launcher::CommandType::Launch, track, scene);
        }

        fn until(&mut self, end: f64) {
            while self.tick < end {
                self.buffer.clear();
                let tick = self.tick;
                launcher::play_block(
                    &mut self.runtime,
                    &self.song,
                    self.song.clip_grid.as_ref().unwrap(),
                    &self.index,
                    tick,
                    Self::BLOCK,
                    Self::TPS,
                    &mut self.buffer,
                    false,
                    Some(&self.schedule),
                    true,
                    false,
                    &mut self.notes,
                    false,
                );
                self.notes.process(&mut self.buffer, Self::BLOCK, Self::TPS);
                for e in self.buffer.as_slice() {
                    self.events.push(Event { tick: tick + e.sample_offset as f64 * Self::TPS, e: *e });
                }
                self.tick += Self::BLOCK as f64 * Self::TPS;
            }
        }

        fn ons_of(&self, key: i32) -> Vec<f64> {
            self.events
                .iter()
                .filter(|ev| ev.e.r#type == NoteEventType::On && ev.e.key == key)
                .map(|ev| ev.tick)
                .collect()
        }
        fn offs_of(&self, key: i32) -> Vec<f64> {
            self.events
                .iter()
                .filter(|ev| ev.e.r#type == NoteEventType::Off && ev.e.key == key)
                .map(|ev| ev.tick)
                .collect()
        }
    }

    fn close_to(a: f64, b: f64, tolerance: f64) -> bool {
        (a - b).abs() <= tolerance
    }

    #[test]
    fn launch_waits_for_the_quantisation() {
        let mut s = pattern_song(PPQ / 2);
        launcher::set_clip(&mut s, 0, 0, pattern_clip(0, BAR));
        launcher::set_clip(&mut s, 1, 0, pattern_clip(1, BAR));
        launcher::settings_at(s.clip_grid.as_mut().unwrap(), 1, 0).unwrap().quant = LaunchQuant::Quarter;
        let mut r = Run::new(s);

        r.until(BAR as f64 / 8.0); // an eighth into the first bar
        r.launch(0, 0); // the global 1 bar
        r.launch(1, 0); // its own 1/4
        r.until(2.0 * BAR as f64 - 2.0 * Run::BLOCK as f64 * Run::TPS);
        let first = r.ons_of(60);
        let second = r.ons_of(61);
        assert!(first.len() == 1 && close_to(first[0], BAR as f64, 2.0)); // not before the bar
        assert!(!second.is_empty() && close_to(second[0], PPQ as f64, 2.0));
        assert!(r.runtime.player.playing_on(0) >= 0);
        assert_eq!(r.runtime.tracks[0].playing.load(Ordering::Relaxed), 0);
        assert!(r.runtime.any_playing.load(Ordering::Relaxed));
    }

    #[test]
    fn no_quantisation_and_exact_grid_point() {
        let mut s = pattern_song(PPQ / 2);
        launcher::set_clip(&mut s, 0, 0, pattern_clip(0, BAR));
        s.clip_grid.as_mut().unwrap().global_quant = LaunchQuant::None;
        let mut r = Run::new(s);
        r.until(100.0);
        let at = r.tick;
        r.launch(0, 0);
        r.until(at + 200.0);
        assert!(r.ons_of(60).len() == 1 && close_to(r.ons_of(60)[0], at, 2.0));

        // launched exactly on a grid point, it starts there
        let mut s2 = pattern_song(PPQ / 2);
        launcher::set_clip(&mut s2, 0, 0, pattern_clip(2, BAR));
        let mut r2 = Run::new(s2);
        r2.launch(0, 0); // tick 0 is on the bar
        r2.until(100.0);
        assert!(r2.ons_of(62).len() == 1 && close_to(r2.ons_of(62)[0], 0.0, 2.0));
    }

    #[test]
    fn legato_keeps_the_position() {
        let mut s = pattern_song(PPQ / 2);
        // a second note in the middle of each bar, to hear where the new clip starts
        for p in &mut s.patterns {
            let mut n = p.notes[0].clone();
            n.start = BAR / 2;
            n.key += 20;
            p.notes.push(n);
        }
        launcher::set_clip(&mut s, 0, 0, pattern_clip(0, BAR));
        launcher::set_clip(&mut s, 0, 1, pattern_clip(1, BAR));
        launcher::settings_at(s.clip_grid.as_mut().unwrap(), 0, 1).unwrap().legato = true;
        launcher::settings_at(s.clip_grid.as_mut().unwrap(), 0, 1).unwrap().quant = LaunchQuant::Quarter;
        let mut r = Run::new(s);
        r.launch(0, 0);
        r.until(PPQ as f64 + PPQ as f64 / 2.0); // 1.5 beats into the first clip
        r.launch(0, 1); // on beat 2 it takes over at position 2 beats
        r.until(BAR as f64 - 2.0 * Run::BLOCK as f64 * Run::TPS);
        assert!(r.ons_of(61).is_empty());
        assert!(r.ons_of(81).len() == 1 && close_to(r.ons_of(81)[0], 2.0 * PPQ as f64, 2.0));
        assert!(r.ons_of(80).is_empty()); // the first clip's own middle note never came
    }

    #[test]
    fn one_pass_clip_and_stops() {
        {
            let mut s = pattern_song(PPQ / 2);
            launcher::set_clip(&mut s, 0, 0, pattern_clip(0, BAR));
            launcher::settings_at(s.clip_grid.as_mut().unwrap(), 0, 0).unwrap().r#loop = false;
            let mut r = Run::new(s);
            r.launch(0, 0);
            r.until(3.0 * BAR as f64);
            assert_eq!(r.ons_of(60).len(), 1);
            assert_eq!(r.runtime.player.playing_on(0), -1);
            assert_eq!(r.runtime.tracks[0].playing.load(Ordering::Relaxed), -1);
            assert!(!r.runtime.any_playing.load(Ordering::Relaxed));
        }
        {
            // a track's stop waits for the global quantisation; so does stop all
            let mut s = pattern_song(PPQ / 2);
            launcher::set_clip(&mut s, 0, 0, pattern_clip(0, BAR));
            launcher::set_clip(&mut s, 1, 0, pattern_clip(1, BAR));
            let mut r = Run::new(s);
            r.launch(0, 0);
            r.launch(1, 0);
            r.until(BAR as f64 / 4.0);
            r.command(launcher::CommandType::StopTrack, 0, 0);
            r.until(BAR as f64 - 2.0 * Run::BLOCK as f64 * Run::TPS);
            assert!(r.runtime.player.playing_on(0) >= 0); // not yet
            r.until(BAR as f64 + BAR as f64 / 4.0);
            assert_eq!(r.runtime.player.playing_on(0), -1);
            assert_eq!(r.ons_of(60).len(), 1);
            assert_eq!(r.ons_of(61).len(), 2);
            r.command(launcher::CommandType::StopAll, 0, 0);
            r.until(2.0 * BAR as f64 + BAR as f64 / 4.0);
            assert_eq!(r.runtime.player.playing_on(1), -1);
            assert_eq!(r.ons_of(61).len(), 2);
        }
    }

    #[test]
    fn a_track_plays_one_clip_and_repeated_keys_survive() {
        let mut s = pattern_song(2 * BAR); // notes longer than the clip's bar: only a cut ends them
        s.patterns[0].length_ticks = BAR;
        launcher::set_clip(&mut s, 0, 0, pattern_clip(0, BAR));
        launcher::set_clip(&mut s, 0, 1, pattern_clip(1, BAR));
        let mut r = Run::new(s);
        r.launch(0, 0);
        r.until(BAR as f64 + BAR as f64 / 2.0);
        r.launch(0, 1);
        r.until(2.0 * BAR as f64 + BAR as f64 / 2.0);
        assert_eq!(r.runtime.tracks[0].playing.load(Ordering::Relaxed), 1);
        assert!(r.ons_of(61).len() == 1 && close_to(r.ons_of(61)[0], 2.0 * BAR as f64, 2.0));
        // the old clip's note ended at the switch, not at its own end
        assert!(r.offs_of(60).iter().any(|&t| close_to(t, 2.0 * BAR as f64, 8.0)));
        assert_eq!(r.notes.sounding(), 1); // only the new clip's note
    }
}


// ---------------------------------------------------------------- RenderAhead.cpp pure half (tests/RenderAhead190gqTests.inc)

mod render_ahead_tests {
    use crate::render_ahead::renderahead as ra;
    use lynx_core::song::markerplan::{JumpKind, MarkerJump, MarkerPlan};

    #[test]
    fn targets_are_a_seqlock() {
        let t = ra::Targets::default();
        let (mut ch, mut tr) = ([0i32; ra::MAX_CHANNELS], [0i32; ra::MAX_TRACKS]);
        let (mut nc, mut nt, mut version) = (0, 0, u32::MAX);
        t.publish(&[3, 5], &[7]);
        assert!(t.read(&mut ch, &mut nc, &mut tr, &mut nt, &mut version));
        assert_eq!((nc, nt), (2, 1));
        assert!(ch[0] == 3 && ch[1] == 5 && tr[0] == 7);
        // unchanged since the version read: nothing
        assert!(!t.read(&mut ch, &mut nc, &mut tr, &mut nt, &mut version));
        t.tweaked();
        assert_eq!(t.tweak_count(), 1);
    }

    #[test]
    fn plans_blocks_as_the_callback_does() {
        let mut m = ra::TransportModel::new();
        m.sample_rate = 44100.0;
        m.device_block = 64;
        m.song_mode = true;
        m.loop_start = 960.0;
        m.loop_end = 1920.0;
        let tps = ra::transport_tps(120.0, 44100.0);
        // inside the loop: one sub-block of the whole device block
        let a = ra::plan_sub_block(&m, 1000.0, 0, tps);
        assert!(a.start == 1000.0 && a.samples == 64 && a.next == 1000.0 + 64.0 * tps && !a.last);
        // the loop's end inside the block: split there, the position back to the loop's start
        let before = 1920.0 - 10.5 * tps;
        let b = ra::plan_sub_block(&m, before, 0, tps);
        assert_eq!(b.samples, 11);
        assert_eq!(b.next, 960.0);
        let c = ra::plan_sub_block(&m, b.next, b.samples, tps);
        assert!(c.start == 960.0 && c.samples == 53);
        // already past the end (a seek there): wrapped first
        let d = ra::plan_sub_block(&m, 1925.0, 0, tps);
        assert!(d.start == 960.0 && d.samples == 64);
        // no loop region: the song's end
        m.loop_start = 0.0;
        m.loop_end = 0.0;
        m.song_end = 3840.0;
        let e = ra::plan_sub_block(&m, 3840.0 - 5.2 * tps, 0, tps);
        assert!(e.samples == 6 && e.next == 0.0);
        // Pattern mode: the position runs on
        m.song_mode = false;
        let f = ra::plan_sub_block(&m, 5000.0, 0, tps);
        assert!(f.samples == 64 && f.next == 5000.0 + 64.0 * tps);
        // a marker jump inside the block: nothing after it is foreseen
        m.song_mode = true;
        let mut plan = MarkerPlan::default();
        plan.count = 1;
        plan.jumps[0] = MarkerJump { at: 3000, kind: JumpKind::Jump, to: 100 };
        m.markers = Some(plan);
        m.song_end = 0.0;
        let g = ra::plan_sub_block(&m, 3000.0 - 20.2 * tps, 0, tps);
        assert!(g.samples == 21 && g.last);
        // the user's quantized jump waiting: the same
        if let Some(p) = &mut m.markers {
            p.count = 0;
        }
        m.pending_at = 2000.0;
        let h = ra::plan_sub_block(&m, 2000.0 - 3.5 * tps, 0, tps);
        assert!(h.samples == 4 && h.last);
    }

    #[test]
    fn probe_verdict_rules() {
        // a CPU win with no more overruns
        assert!(ra::probe_verdict(0.6, 0.5, 10.0, 10.0).keep);
        // clearly fewer overruns at a little more CPU
        let v = ra::probe_verdict(0.6, 0.61, 20.0, 3.0);
        assert!(v.keep && v.for_overruns);
        // neither
        assert!(!ra::probe_verdict(0.6, 0.7, 20.0, 19.0).keep);
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp mixer matrix (tests/Fader171cTests.inc)

mod rack_render_tests {
    use crate::rack_render as rr;
    use lynx_core::song::MixerTrack;

    #[test]
    fn the_mixer_matrix_laws() {
        let mut t = MixerTrack::default();
        // unity: the identity
        let m = rr::mixer_matrix(&t, 0.8, 0.0, false);
        assert!((m.ll - 1.0).abs() < 1e-6 && m.rr == m.ll && m.rl == 0.0 && m.lr == 0.0);
        // invert phase flips both sides
        t.invert_phase = true;
        let m = rr::mixer_matrix(&t, 0.8, 0.0, false);
        assert!((m.ll + 1.0).abs() < 1e-6 && m.rr == m.ll);
        t.invert_phase = false;
        // a silent fader is a zero matrix
        let m = rr::mixer_matrix(&t, 0.0, 0.3, false);
        assert!(m == rr::MixerMatrix { ll: 0.0, rl: 0.0, lr: 0.0, rr: 0.0 });
        // hard right: the left side folds into the right
        let m = rr::mixer_matrix(&t, 0.8, 1.0, false);
        assert!(m.ll < 0.01 && m.lr > 0.0 && m.rr > m.ll);
        // swap channels trades the outputs
        let plain = rr::mixer_matrix(&t, 0.5, -0.4, false);
        t.swap_channels = true;
        let swapped = rr::mixer_matrix(&t, 0.5, -0.4, false);
        assert!(swapped.ll == plain.lr && swapped.rr == plain.rl && swapped.lr == plain.ll && swapped.rl == plain.rr);
    }

    #[test]
    fn the_matrix_glides_and_converges() {
        let n = 512;
        let in_l = vec![0.25f32; n];
        let in_r = vec![-0.25f32; n];
        let mut out_l = vec![0.0; n];
        let mut out_r = vec![0.0; n];
        let to = rr::MixerMatrix { ll: 0.5, rl: 0.0, lr: 0.0, rr: 0.5 };
        let reached = rr::apply_matrix(&in_l, &in_r, &mut out_l, &mut out_r, n, rr::MixerMatrix::default(), &to);
        assert!(reached == to);
        assert!((out_l[n - 1] - 0.125).abs() < 1e-6);
        assert!((out_r[n - 1] + 0.125).abs() < 1e-6);
        // NaN: no previous matrix, starts at the target
        let m = rr::apply_matrix(&in_l, &in_r, &mut out_l, &mut out_r, 4, rr::MixerMatrix { ll: f32::NAN, ..Default::default() }, &to);
        assert!(m == to);
        assert_eq!(out_l[0], 0.125);
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp level / block helpers (tests/Fader171c, Auto125)

mod rack_level_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{
        Automation, AutomationPoint, AutomationTarget, AutomationTargetKind, MixerTrack, PatternEvents, Song,
    };

    #[test]
    fn live_levels_follow_the_song() {
        let mut song = Song::default();
        song.mixer.assign(vec![MixerTrack::default(); 4]);
        let live = rr::LiveLevels::new(&song);
        assert!(live.matches(&song));
        assert_eq!(live.mixer_volume.len(), song.mixer.size());
        assert_eq!(live.mixer_volume[2].load(), song.mixer[2].volume);

        song.mixer[2].volume = 0.3;
        song.mixer[3].pan = -0.5;
        song.mixer[1].stereo = 0.25;
        live.store(&song);
        assert!(live.mixer_volume[2].load() == 0.3 && live.mixer_pan[3].load() == -0.5 && live.mixer_stereo[1].load() == 0.25);

        // another layout: not matched, nothing written
        song.mixer.push(MixerTrack::default());
        song.mixer[2].volume = 0.9;
        assert!(!live.matches(&song));
        live.store(&song);
        assert_eq!(live.mixer_volume[2].load(), 0.3);
    }

    #[test]
    fn slots_of_target_finds_clips_and_pattern_lanes() {
        let mut song = Song::default();
        let target = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 0, slot: 0, param: 0 };
        song.automations.push(Automation { target, points: vec![AutomationPoint::default()].into(), ..Default::default() });
        song.patterns.push(Default::default());
        song.patterns[0].events.push(PatternEvents {
            target,
            events: vec![lynx_core::song::PatternEvent { tick: 0, value: 0.5 }],
        });
        let mut slots = Vec::new();
        rr::slots_of_target(&song, &target, &mut slots);
        assert_eq!(slots, vec![0, 1]);
        // a target nothing plays: none
        rr::slots_of_target(&song, &AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() }, &mut slots);
        assert!(slots.is_empty());
        // no target at all: none
        rr::slots_of_target(&song, &AutomationTarget::default(), &mut slots);
        assert!(slots.is_empty());
    }

    #[test]
    fn block_helpers() {
        let l = [0.1f32, -0.5, 0.25, 0.0];
        let r = [0.1f32, 0.5, -0.25, 0.0];
        assert_eq!(rr::peak_of(&l), 0.5);
        assert!((rr::squares_of(&l) - (0.01 + 0.25 + 0.0625)).abs() < 1e-6);
        assert!((rr::products_of(&l, &r) - (0.01 - 0.25 - 0.0625)).abs() < 1e-6);
        assert!(rr::finite_block(&l, &r));
        assert!(!rr::finite_block(&[f32::NAN, 0.0], &r[..2]));
        assert!(!rr::finite_block(&[f32::INFINITY, 0.0], &r[..2]));
        assert!(rr::any_above(&l, &r, 0.4));
        assert!(!rr::any_above(&l, &r, 0.6));
        // a NaN is never above a level
        assert!(!rr::any_above(&[f32::NAN; 40], &[0.0; 40], 0.0));
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp Master level (chunkMaster)

mod rack_master_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{MixerTrack, Song};

    #[test]
    fn master_level_follows_fader_mute_and_meter() {
        let mut song = Song::default();
        let comp = rr::Compensation::default();
        let view = rr::AutomationClipsView::default();
        let mut inp = rr::MasterLevelInput {
            comp: &comp,
            view: &view,
            live: None,
            has_automation: false,
            mixer_volume_auto: -1,
            mixer_pan_auto: -1,
            meters: true,
        };
        // no mixer: unity, nothing muted
        let m = rr::master_levels(&song, &inp);
        assert_eq!(m.target, rr::MixerMatrix::default());
        assert!(m.muted_level.is_none());

        let mut master = MixerTrack::default();
        master.volume = 0.8;
        master.pan = -0.3;
        master.stereo = 0.2;
        song.mixer.assign(vec![master.clone(), MixerTrack::default()]);
        let level = rr::mixer_matrix_stereo(&master, 0.8, -0.3, song.pan_triangular, 0.2);
        let m = rr::master_levels(&song, &inp);
        assert_eq!(m.target, level);
        assert!(m.muted_level.is_none());

        // muted: the fader targets zero, the meter still shows the level
        song.mixer[0].muted = true;
        let m = rr::master_levels(&song, &inp);
        assert_eq!(m.target, rr::MixerMatrix { ll: 0.0, rl: 0.0, lr: 0.0, rr: 0.0 });
        assert_eq!(m.muted_level, Some(level));
        // no meter: nothing to show
        inp.meters = false;
        assert!(rr::master_levels(&song, &inp).muted_level.is_none());
        inp.meters = true;
        // muted inserts skip: the meter shows nothing either
        song.muted_inserts_skip = true;
        assert!(rr::master_levels(&song, &inp).muted_level.is_none());
    }

    #[test]
    fn live_levels_and_automation_move_the_master() {
        let mut song = Song::default();
        song.mixer.assign(vec![MixerTrack::default(); 2]);
        song.mixer[0].volume = 0.8;
        song.mixer[0].pan = 0.0;
        song.mixer[0].stereo = 0.0;
        let live = rr::LiveLevels::new(&song);
        // no live snapshot, a bad index: the snapshot's value
        assert_eq!(rr::live_level(None, 0, 0.8), 0.8);
        assert_eq!(rr::live_level(Some(&live.mixer_volume), -1, 0.8), 0.8);
        assert_eq!(rr::live_level(Some(&live.mixer_volume), 99, 0.8), 0.8);
        // the UI's drag wins
        live.mixer_volume[0].store(0.2);
        live.mixer_pan[0].store(0.5);
        assert_eq!(rr::live_level(Some(&live.mixer_volume), 0, 0.8), 0.2);

        // automation: the evaluated slot value replaces the fader / knob
        let values = [0.4f32, 0.6];
        let comp = rr::Compensation { values: &values, ..Default::default() };
        let view = rr::AutomationClipsView::default();
        let inp = rr::MasterLevelInput {
            comp: &comp,
            view: &view,
            live: Some(&live),
            has_automation: true,
            mixer_volume_auto: 0,
            mixer_pan_auto: 1,
            meters: true,
        };
        // pan: the knob 0.5 reads as 0.75 (0..1), automated to 0.6, back to -1..1
        let pan = 0.6f32 * 2.0 - 1.0;
        let expected = rr::mixer_matrix_stereo(&song.mixer[0], 0.4, pan, song.pan_triangular, 0.0);
        assert_eq!(rr::master_levels(&song, &inp).target, expected);
        // without automation the live knob values are used
        let inp = rr::MasterLevelInput { has_automation: false, ..inp };
        let expected = rr::mixer_matrix_stereo(&song.mixer[0], 0.2, 0.5, song.pan_triangular, 0.0);
        assert_eq!(rr::master_levels(&song, &inp).target, expected);
    }

    #[test]
    fn the_master_path_ignores_vca_gain_and_mutes_to_silence() {
        fn render_master(song: &Song) -> (Vec<f32>, Vec<f32>) {
            let graph = rr::build_mixer_graph(song, &[]);
            let mut core = rr::RackCore::default();
            let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
            core.process(song, &graph, 64, &mut l, &mut r, &mut |_, _, _, lb, rb| {
                lb.fill(1.0);
                rb.fill(1.0);
                true
            });
            (l, r)
        }

        let mut song = Song::default();
        song.mixer.assign(vec![MixerTrack::default(), MixerTrack::default()]);
        song.mixer[0].volume = 0.8;
        song.channels.assign(vec![lynx_core::song::ChannelDef { mixer_track: 0, ..Default::default() }]);
        let plain = render_master(&song);
        assert!(plain.0[0].abs() > 0.1, "master L = {}", plain.0[0]);
        // the Master is not a processTrack insert: a VCA on it does not scale it (chunkMaster)
        song.vcas.push(lynx_core::song::Vca { members: vec![0], level: 0.5, ..Default::default() });
        assert_eq!(render_master(&song), plain, "the Master took the VCA gain");
        // a muted Master outputs silence (its meter level is the meter's business)
        song.mixer[0].muted = true;
        let muted = render_master(&song);
        assert!(muted.0.iter().all(|v| *v == 0.0) && muted.1.iter().all(|v| *v == 0.0), "muted Master = {muted:?}");
    }

    #[test]
    fn muted_meter_peaks_are_the_levels_output() {
        let m = rr::MixerMatrix { ll: 0.5, rl: 0.25, lr: -0.5, rr: 2.0 };
        let l = [1.0f32, -0.5];
        let r = [0.5f32, 0.25];
        // left max(|0.5·1 + 0.25·0.5|, |0.5·−0.5 + 0.25·0.25|) = 0.625
        // right max(|2·0.5 − 0.5·1|, |2·0.25 + 0.5·0.5|) = 0.75
        assert_eq!(rr::muted_peak(&m, &l, &r), (0.625, 0.75));
        // the shorter block
        assert_eq!(rr::muted_peak(&m, &l[..1], &r), (0.625, 0.5));
        // nothing
        assert_eq!(rr::muted_peak(&m, &[], &[]), (0.0, 0.0));
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp event lanes in Song mode (updateAutomation)

mod rack_event_lane_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{AutomationTarget, Clip, ClipKind, PatternEvent, PatternEvents, Song};

    fn lane_song() -> Song {
        let mut song = Song::default();
        song.patterns.push(Default::default());
        song.patterns.push(Default::default());
        // pattern 0: lane 0 is 0.25, then 0.75 at tick 50
        song.patterns[0].events.push(PatternEvents {
            target: AutomationTarget::default(),
            events: vec![PatternEvent { tick: 0, value: 0.25 }, PatternEvent { tick: 50, value: 0.75 }],
        });
        // pattern 1: lane 0 stays 0.5
        song.patterns[1].events.push(PatternEvents {
            target: AutomationTarget::default(),
            events: vec![PatternEvent { tick: 0, value: 0.5 }],
        });
        // pattern 0 plays 200..300, pattern 1 plays 250..350
        song.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, start: 200, length: 100, ..Default::default() });
        song.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 1, start: 250, length: 100, ..Default::default() });
        song
    }

    #[test]
    fn event_lane_values_follow_the_playing_clip() {
        let song = lane_song();
        let clips = rr::pattern_clips(&song);
        let lane = rr::EventLane { pattern: 0, lane: 0, slot: 0, shared: -1 };
        // before the first clip: no value (the target keeps its own)
        let (v, from) = rr::event_lane_value(&song, &clips, &lane, 100.0, &[]);
        assert!(v.is_nan() && from == f64::NEG_INFINITY);
        // inside: the events at the clip's own position (song 210 -> pattern tick 10 -> 0.25)
        assert_eq!(rr::event_lane_value(&song, &clips, &lane, 210.0, &[]), (0.25, 200.0));
        assert_eq!(rr::event_lane_value(&song, &clips, &lane, 260.0, &[]), (0.75, 200.0));
        // after it: the value it ended with (read at its last sample)
        assert_eq!(rr::event_lane_value(&song, &clips, &lane, 400.0, &[]), (0.75, 200.0));
        // a bad lane reads nothing
        let bad = rr::EventLane { pattern: 9, lane: 0, slot: 0, shared: -1 };
        assert!(rr::event_lane_value(&song, &clips, &bad, 260.0, &[]).0.is_nan());

        // shared target: the pattern whose clip started last wins (350: only pattern 1 plays)
        let (lanes, shared, _) = rr::event_lanes(&song, 0, 64);
        assert_eq!(lanes.len(), 2);
        assert_eq!(shared.len(), 1);
        let mut values = vec![f32::NAN; 4];
        rr::event_lane_values(&song, &clips, &lanes, &shared, 260.0, &[], &mut values);
        assert_eq!(values[lanes[shared[0][0] as usize].shared as usize], 0.5);
        rr::event_lane_values(&song, &clips, &lanes, &shared, 240.0, &[], &mut values);
        assert_eq!(values[lanes[shared[0][0] as usize].shared as usize], 0.25);
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp buffers

mod rack_buffers_tests {
    use crate::rack_render as rr;

    #[test]
    fn buffers_are_clamped_and_indexed() {
        // sizes are clamped to the renderer's limits
        let b = rr::Buffers::new(0, 0, 0);
        assert!(b.channels == 1 && b.tracks == 1 && b.frames == 1);
        let b = rr::Buffers::new(10_000, 10_000, 10_000);
        assert!(b.channels as usize == rr::MAX_RENDER_CHANNELS);
        assert!(b.tracks as usize == rr::MAX_MIXER_TRACKS);
        assert_eq!(b.frames as usize, rr::CHUNK_CAPACITY);

        // the mix holds every track's two sides for `frames`
        let mut b = rr::Buffers::new(2, 3, 128);
        assert_eq!(b.mix.len(), 3 * 2 * 128);
        assert_eq!(b.channel.len(), 2 * 2 * rr::CHUNK_CAPACITY);
        assert_eq!(b.scratch.len(), 3 * 2 * rr::CHUNK_CAPACITY);
        b.raw_track_mut(1, 0, 0).unwrap()[0] = 0.5;
        assert_eq!(b.raw_track(1, 0, 0).unwrap()[0], 0.5);
        // the piece offset starts inside that track's own frames
        assert_eq!(b.raw_track(1, 0, 10).unwrap().len(), 118);
        assert_eq!(b.raw_track(1, 0, 128), None);
        assert_eq!(b.raw_track(3, 0, 0), None);
        assert_eq!(b.raw_track(0, 2, 0), None);
        assert_eq!(b.channel_buffer(1, 1).unwrap().len(), rr::CHUNK_CAPACITY);
        assert_eq!(b.channel_buffer(2, 0), None);
        assert_eq!(rr::Buffers::tap_offset(1, 1, 7), (1 * 2 + 1) * rr::CHUNK_CAPACITY + 7);
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp FL tick clock

mod rack_tick_tests {
    use crate::rack_render as rr;
    use lynx_core::song::Song;

    #[test]
    fn the_fl_tick_clock_is_an_exact_running_sum() {
        let mut c = rr::FlTickClock { spt: 2.3, origin: 10, ..Default::default() };
        assert_eq!(c.start(0), 0);
        let mut previous = 0;
        for j in 1..=200 {
            let at = c.start(j);
            assert!(at >= previous, "tick {j} starts at {at}, before {previous}");
            assert_eq!(c.tick_at(at), 10 + j); // the first sample of tick j is in tick j
            previous = at;
        }
        // a sample inside tick 5 is still tick 5
        let five = c.start(5);
        assert_eq!(c.tick_at(five), 15);
        if five > 0 {
            assert_eq!(c.tick_at(five - 1), 14);
        }
        // the nearest-sample rule for a piece's FL tick
        assert_eq!(rr::fl_tick_of(10.0, 0.5, 1.0), 10.0);
        // a song with LYNX's own timing has no FL ticks
        assert_eq!(rr::fl_automation_ticks_of(&Song::default()), 0.0);
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp slot setup equality

mod rack_slot_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{EffectBranch, EffectLink, EffectSlot};

    #[test]
    fn a_container_is_reused_only_when_its_setup_is_unchanged() {
        let a = EffectSlot::default();
        assert!(rr::same_slot_setup(&a, &a.clone()));
        assert!(rr::same_container(&a, &a.clone()));

        let mut b = a.clone();
        b.mix = 0.5;
        assert!(!rr::same_slot_setup(&a, &b));
        assert!(rr::same_container(&a, &b)); // the container only looks at its branches

        let mut c = a.clone();
        c.branches.push(EffectBranch { gain: 1.0, chain: vec![EffectSlot::default()] });
        assert!(!rr::same_branches(&a, &c));
        let mut d = a.clone();
        d.branches = c.branches.clone();
        assert!(rr::same_branches(&c, &d) && rr::same_container(&c, &d));

        // a nested child's setup counts
        d.branches[0].chain[0].enabled = false;
        assert!(!rr::same_branches(&c, &d));

        // a branch gain or a link's target counts
        let mut e = c.clone();
        e.branches[0].gain = 0.5;
        assert!(!rr::same_branches(&c, &e));
        let mut f = c.clone();
        f.links.push(EffectLink { branch: 0, source: 1, target: 2, param: 3, curve: vec![0.5] });
        assert!(!rr::same_branches(&c, &f));
        let mut g = c.clone();
        g.links = f.links.clone();
        assert!(rr::same_branches(&f, &g));
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp song analysis helpers

mod rack_analysis_tests {
    use crate::rack_render as rr;
    use lynx_core::song::pattern::Pattern;
    use lynx_core::song::{ChannelDef, Clip, ClipKind, InstrumentKind, Note, Song};

    #[test]
    fn clip_shift_needs_a_pitched_audio_clip() {
        let mut song = Song::default();
        song.channels.push(ChannelDef { instrument: InstrumentKind::AudioClip, ..Default::default() });
        song.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, pitch: 1.0, length: 10, ..Default::default() });
        assert!(rr::clip_shift_wanted(&song, 0));
        song.channels[0].sampler.keep_pitch = true;
        assert!(!rr::clip_shift_wanted(&song, 0)); // keeps its pitch
        song.channels[0].sampler.keep_pitch = false;
        song.playlist[0].pitch = 0.0;
        assert!(!rr::clip_shift_wanted(&song, 0)); // no pitched clip
        song.playlist[0].pitch = 1.0;
        song.playlist[0].kind = ClipKind::Pattern;
        assert!(!rr::clip_shift_wanted(&song, 0));
        assert!(!rr::clip_shift_wanted(&song, 1)); // no such channel
    }

    #[test]
    fn notes_are_indexed_by_channel() {
        let mut p = Pattern::default();
        p.notes.push(Note { channel: 2, ..Default::default() });
        p.notes.push(Note { channel: 1, ..Default::default() });
        let index = rr::notes_by_channel(&[p]);
        assert_eq!(index[0], vec![(1, 1), (2, 0)]);
        // an ordered pattern keeps its own order
        let mut q = Pattern::default();
        q.notes.push(Note { channel: 0, ..Default::default() });
        q.notes.push(Note { channel: 0, ..Default::default() });
        assert_eq!(rr::notes_by_channel(&[q])[0], vec![(0, 0), (0, 1)]);
    }

    // tests/Ram190gnTests.inc `song_analysis_bounds_the_voices`: a short note per bar holds 1-2 shifters, none
    // holds none, a looping sample (infinite voice) holds all 8, and a Layer's chord counts for its child.
    #[test]
    fn voice_bound_follows_the_song_analysis() {
        use lynx_core::song::project::{PatternBlock, PlayMode};
        use lynx_core::song::PPQ as TICKS;
        // r190gn::song(1, {62}, ppq/4, 4): one sampler, one note per 4-beat bar, a 4-bar pattern clip, 128 BPM
        let make = || {
            let mut song = Song::default();
            song.bpm = 128.0;
            song.mode = PlayMode::Song;
            song.channels.push(ChannelDef {
                instrument: InstrumentKind::Sampler,
                sample_path: "tone.wav".to_string(),
                ..Default::default()
            });
            song.channels[0].sampler.keep_pitch = true;
            let mut p = Pattern::default();
            p.length_ticks = TICKS * 4;
            p.notes.push(Note { start: 0, length: TICKS / 4, channel: 0, key: 62, ..Default::default() });
            song.patterns.push(p);
            song.playlist.push(Clip {
                kind: ClipKind::Pattern,
                pattern: 0,
                start: 0,
                length: TICKS * 4 * 4,
                ..Default::default()
            });
            song
        };
        // plan: fastest tempo 128 BPM, no Pattern Blocks to expand
        let song = make();
        let plan = rr::voice_plan(&song);
        assert_eq!(plan.ticks_per_second, 128.0 * TICKS as f64 / 60.0);
        assert!(plan.expanded.is_none());
        assert_eq!(plan.song_notes, rr::notes_by_channel(&song.patterns));
        // ~1.9 s voices (0.2 s sample stretched over 4 beats) a bar apart: at most 2 at once
        let held = rr::voices_at_once(&song, &plan, 0, 1.9);
        assert!((1..=2).contains(&held), "held {held}");
        assert_eq!(held, 2);
        // no notes: none held (the live reserve is the stock's, not the plan's)
        let mut quiet = make();
        quiet.patterns[0].notes.clear();
        let plan = rr::voice_plan(&quiet);
        assert_eq!(rr::voices_at_once(&quiet, &plan, 0, 1.9), 0);
        // a looping sample has no known end: all 8
        assert_eq!(rr::voices_at_once(&song, &rr::voice_plan(&song), 0, f64::INFINITY), 8);
        assert_eq!(rr::voices_at_once(&song, &rr::voice_plan(&song), 0, f64::NAN), 8);
        // a Layer plays the channel: its 6-note chord counts for the child
        let mut layered = make();
        layered.patterns[0].notes[0].channel = 1;
        let mut layer = ChannelDef { instrument: InstrumentKind::Layer, ..Default::default() };
        layer.layer.children = vec![0];
        layered.channels.push(layer);
        for k in [64, 65, 67, 69, 71] {
            layered.patterns[0].notes.push(Note { start: 0, length: TICKS / 4, channel: 1, key: k, ..Default::default() });
        }
        let plan = rr::voice_plan(&layered);
        assert!(rr::voices_at_once(&layered, &plan, 0, 1.9) >= 6);
        // ...unless the Layer arpeggiates (its notes can come from elsewhere)
        layered.channels[1].arp.direction = 1;
        let plan = rr::voice_plan(&layered);
        assert_eq!(rr::voices_at_once(&layered, &plan, 0, 1.9), 8);
        // an arpeggiator on the channel itself, and a VFX channel anywhere, also keep all 8
        let mut arped = make();
        arped.channels[0].arp.direction = 1;
        assert_eq!(rr::voices_at_once(&arped, &rr::voice_plan(&arped), 0, 1.9), 8);
        let mut vfx = make();
        vfx.channels.push(ChannelDef { instrument: InstrumentKind::Vfx, ..Default::default() });
        assert_eq!(rr::voices_at_once(&vfx, &rr::voice_plan(&vfx), 0, 1.9), 8);
        // bounds: no such channel, or a plan that knows no tempo
        assert_eq!(rr::voices_at_once(&song, &rr::voice_plan(&song), 9, 1.9), 8);
        assert_eq!(rr::voices_at_once(&song, &rr::VoicePlan::default(), 0, 1.9), 8);
        // slide notes do not held a voice of their own
        let mut slid = make();
        slid.patterns[0].notes[0].slide = true;
        assert_eq!(rr::voices_at_once(&slid, &rr::voice_plan(&slid), 0, 1.9), 0);
        // a chord of short voices: exactly the chord's size
        let mut chord = make();
        for k in [65, 67] {
            chord.patterns[0].notes.push(Note { start: 0, length: TICKS / 4, channel: 0, key: k, ..Default::default() });
        }
        assert_eq!(rr::voices_at_once(&chord, &rr::voice_plan(&chord), 0, 0.1), 3);
        // echo repeats held voices of their own: note + 2 echoes, all overlapping within the slack
        let mut echoed = make();
        echoed.channels[0].misc.echo.feedback = 0.5;
        echoed.channels[0].misc.echo.echoes = 2;
        echoed.channels[0].misc.echo.time_beats = 0.25;
        assert_eq!(rr::voices_at_once(&echoed, &rr::voice_plan(&echoed), 0, 0.01), 3);
        // an audio clip of the channel held one voice, with no notes at all
        let mut clipped = make();
        clipped.patterns[0].notes.clear();
        clipped.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, start: 0, length: TICKS, ..Default::default() });
        assert_eq!(rr::voices_at_once(&clipped, &rr::voice_plan(&clipped), 0, 1.9), 1);
        // Pattern Blocks expand into the plan's played song (the pattern becomes a clip at the block's bar)
        let mut blocked = make();
        blocked.pattern_blocks_on = true;
        blocked.blocks = vec![PatternBlock { pattern: 0, start: TICKS * 4, muted: false }];
        let plan = rr::voice_plan(&blocked);
        let expanded = plan.expanded.as_ref().unwrap();
        assert!(expanded.playlist.iter().any(|c| c.kind == ClipKind::Pattern && c.start == TICKS * 4));
        assert_eq!(plan.played_notes.len(), expanded.patterns.len());
        // the block clip overlaps the arranged clip: at the block's bar the previous voice still sounds
        // alongside both clips' notes there
        assert_eq!(rr::voices_at_once(&blocked, &plan, 0, 1.9), 3);
        // pattern mode with its own tempo lane: the plan knows no tempo (ticks stay 0)
        use lynx_core::song::automation::{PatternEvent, PatternEvents};
        use lynx_core::song::{AutomationTarget, AutomationTargetKind};
        let mut pat = make();
        pat.mode = PlayMode::Pattern;
        pat.current_pattern = 0;
        pat.patterns[0].events.push(PatternEvents {
            target: AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() },
            events: vec![PatternEvent { tick: 0, value: 0.5 }],
        });
        let plan = rr::voice_plan(&pat);
        assert_eq!(plan.ticks_per_second, 0.0);
        assert_eq!(rr::voices_at_once(&pat, &plan, 0, 1.9), 8);
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Item {
        instance: u64,
    }

    #[test]
    fn instances_match_by_id_then_by_position() {
        let id = |i: &Item| i.instance;
        let now = [Item { instance: 5 }, Item { instance: 6 }, Item { instance: 7 }];
        let before = [Item { instance: 6 }, Item { instance: 5 }];
        assert_eq!(rr::match_by_instance(&now, Some(&before), 2, id), vec![1, 0, -1]);
        // a new item at an old position keeps it
        let now = [Item { instance: 5 }, Item { instance: 9 }];
        let before = [Item { instance: 5 }, Item { instance: 8 }];
        assert_eq!(rr::match_by_instance(&now, Some(&before), 2, id), vec![0, 1]);
        // a duplicate id finds the old one once
        let now = [Item { instance: 5 }, Item { instance: 5 }];
        let before = [Item { instance: 5 }];
        assert_eq!(rr::match_by_instance(&now, Some(&before), 1, id), vec![0, -1]);
        // no old list: none
        assert_eq!(rr::match_by_instance(&now, None, 0, id), vec![-1, -1]);
    }
}


// ---------------------------------------------------------------- RackRenderer MIDI routes / trigger clips / automation links

mod rack_midi_trigger_link_tests {
    use crate::rack_render as rr;
    use lynx_core::song::pattern::Pattern;
    use lynx_core::song::{
        Automation, AutomationLink, AutomationPoint, AutomationTarget, AutomationTargetKind, ChannelDef, Clip, ClipKind, EffectKind,
        EffectSlot, InstrumentKind, Note, Song, PPQ,
    };

    fn pt(tick: i64, value: f32) -> AutomationPoint {
        AutomationPoint { tick, value, tension: 0.0, mode: 0 }
    }
    fn fader(track: i32) -> AutomationTarget {
        AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: track, slot: 0, param: 0 }
    }
    fn held(target: AutomationTarget, value: f32, length: i64) -> Automation {
        let mut a = Automation { target, ..Default::default() };
        a.points.push(pt(0, value));
        a.points.push(pt(length, value));
        a
    }

    // tests/RackAutomation190owTests.inc's rig: automation 0 (0 -> 1 over two beats), pattern 0 of 16 beats with
    // one pattern clip; a step at beat 4 of no length.
    fn trigger_song() -> Song {
        let mut song = Song::default();
        song.mixer.assign(Song::default_mixer(2));
        let mut a = Automation { target: fader(0), ..Default::default() };
        a.points.push(pt(0, 0.0));
        a.points.push(pt(2 * PPQ, 1.0));
        song.automations.push(a);
        let mut p = Pattern::default();
        p.length_ticks = 16 * PPQ;
        p.auto_notes.push(Note { start: 4 * PPQ, length: 0, channel: 0, ..Default::default() });
        song.patterns.push(p);
        song.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, start: 0, length: 16 * PPQ, ..Default::default() });
        song
    }

    #[test]
    fn trigger_clips_follow_the_pattern_clip() {
        // the step plays at beat 4 for the clip's own length (a step of no length: to its last point)
        let song = trigger_song();
        let out = rr::build_trigger_clips(&song, 1);
        assert!(out.pattern_triggers);
        assert_eq!(out.triggered[0], 1);
        assert_eq!(out.clips[0].len(), 1);
        assert_eq!(out.clips[0][0].start, 4 * PPQ);
        assert_eq!(out.clips[0][0].length, 2 * PPQ);
        assert_eq!(out.clips[0][0].kind, ClipKind::Automation);
        assert_eq!(rr::trigger_length(&song.automations[0], &Note { length: PPQ, ..Default::default() }), PPQ);

        // rackauto190ow_the_pattern_clip_decides_where_its_steps_play: offset clip from beat 8, cut at beat 11
        let mut song = trigger_song();
        song.playlist[0].start = 8 * PPQ;
        song.playlist[0].offset = 2 * PPQ;
        song.playlist[0].length = 4 * PPQ;
        let out = rr::build_trigger_clips(&song, 1);
        assert_eq!(out.clips[0][0].start, 10 * PPQ); // 8 - 2 + 4
        let empty_groups = vec![Vec::new()];
        let no_clips: Vec<Vec<usize>> = vec![Vec::new()];
        let at = |tick: f64| rr::automation_value_at(&song, 0, tick, -1.0, &empty_groups, &no_clips, &out.clips);
        assert!(at(9.5 * PPQ as f64).is_nan());
        assert!((at(10.5 * PPQ as f64) - 0.25).abs() < 1e-6);
        assert!((at(11.5 * PPQ as f64) - 0.75).abs() < 1e-6); // plays on past the clip's end (beat 12)
        // a muted pattern clip starts nothing (but the automation stays triggered)
        song.playlist[0].muted = true;
        let out = rr::build_trigger_clips(&song, 1);
        assert!(out.clips[0].is_empty());
        assert_eq!(out.triggered[0], 1);
    }

    #[test]
    fn a_trigger_and_a_playlist_clip_the_later_start_wins() {
        // rackauto190ow_a_trigger_and_a_playlist_clip_the_later_start_wins
        let mut song = trigger_song();
        song.playlist.clear();
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 0, start: 2 * PPQ, length: 2 * PPQ, ..Default::default() });
        let clips = vec![vec![0usize]];
        let triggers = vec![vec![Clip { kind: ClipKind::Automation, automation: 0, start: 3 * PPQ, length: 2 * PPQ, ..Default::default() }]];
        let groups = vec![Vec::new()];
        let at = |beat: f64| rr::automation_value_at(&song, 0, beat * PPQ as f64, -1.0, &groups, &clips, &triggers);
        assert!((at(3.0) - 0.0).abs() < 1e-6); // the step starts exactly here (the C++ checks beat 3 before adding it)
        assert!((at(3.5) - 0.25).abs() < 1e-6); // the step started later: it plays
        assert!((at(2.5) - 0.25).abs() < 1e-6); // before it, the clip
        assert!((at(4.5) - 0.75).abs() < 1e-6); // the Playlist clip ended; the trigger plays on
        assert!(at(1.0).is_nan());
        // eval_tick reads the playing clip one tick on, capped at its end (round 190tk)
        let v = rr::automation_value_at(&song, 0, 2.5 * PPQ as f64, 3.0 * PPQ as f64, &groups, &clips, &triggers);
        assert!((v - 0.5).abs() < 1e-6);
    }

    #[test]
    fn groups_and_link_slots_follow_the_clip_that_plays() {
        // autolinks190ov_a_shared_control_follows_the_clip_that_plays + issue #97's grouping
        let mut song = Song::default();
        song.mixer.assign(Song::default_mixer(3));
        song.automations.push(held(fader(1), 0.3, 2 * PPQ));
        let mut linked = held(fader(1), 0.8, 2 * PPQ);
        linked.links = vec![
            AutomationLink { target: fader(1), formula: String::new(), scale: Vec::new() },
            AutomationLink { target: fader(2), formula: String::new(), scale: vec![0.2, 0.6] },
        ];
        song.automations.push(linked);
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 0, start: 0, length: 2 * PPQ, ..Default::default() });
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 1, start: 2 * PPQ, length: 2 * PPQ, ..Default::default() });
        let clips = vec![vec![0usize], vec![1usize]];
        let triggers: Vec<Vec<Clip>> = vec![Vec::new(), Vec::new()];
        let zone = vec![0u8, 0];
        let triggered = vec![0u8, 0];

        // the plain automation is not grouped (its peer carries links, so it plays no clips of its own slot)
        let mut groups = rr::automation_groups(&song, 2, &zone, &triggered, &clips, &triggers);
        assert_eq!(groups.followers, vec![0, 0]);
        assert!(groups.groups.iter().all(|g| g.is_empty()));

        let (slots, next) = rr::build_link_slots(&song, 2, &zone, &triggered, &clips, &triggers, &mut groups, 2, 1024);
        assert_eq!(next, 4);
        assert_eq!(slots.len(), 2);
        // fader 1: shared slot (the plain clip + the linked clip), the plain automation became a follower
        assert_eq!(slots[0].automation, -1);
        assert_eq!(slots[0].slot, 2);
        let members: Vec<(i32, i32)> = slots[0].members.iter().map(|m| (m.automation, m.link)).collect();
        assert_eq!(members, vec![(0, -1), (1, 0)]);
        assert_eq!(groups.followers[0], 1);
        // fader 2: the linked clip's second link alone, with its scale
        assert_eq!(slots[1].automation, 1);
        assert_eq!(slots[1].slot, 3);
        assert_eq!(slots[1].scale, vec![0.2f32, 0.6]);
        assert!(slots[1].members.is_empty());

        // the shared slot follows the clip that plays: 0.3 before beat 2, 0.8 after, 0.8 held after the end
        let at = |tick: f64| rr::link_group_value_at(&song, &clips, &slots[0], tick, -1.0);
        assert!((at(PPQ as f64) - 0.3).abs() < 1e-6);
        assert!((at(3.0 * PPQ as f64) - 0.8).abs() < 1e-6);
        assert!((at(5.0 * PPQ as f64) - 0.8).abs() < 1e-6);
        assert!(at(-1.0).is_nan());

        // linkScaled (AutoLinks190ov's scale checks): straight lines between points, clamped
        assert!((rr::link_scaled(&[0.0, 1.0, 0.5], 0.25) - 0.5).abs() < 1e-6);
        assert!((rr::link_scaled(&[0.0, 1.0, 0.5], 0.75) - 0.75).abs() < 1e-6);
        assert_eq!(rr::link_scaled(&[0.0, 1.0, 0.5], 2.0), 0.5);
        assert_eq!(rr::link_scaled(&[], 0.3), 0.3);
    }

    #[test]
    fn several_clips_on_one_target_share_a_slot_lowest_keeps_a_tie() {
        // issue #97: two plain clips on fader 1 group into the later automation's slot
        let mut song = Song::default();
        song.mixer.assign(Song::default_mixer(3));
        song.automations.push(held(fader(1), 0.3, 2 * PPQ));
        song.automations.push(held(fader(1), 0.8, 2 * PPQ));
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 0, start: 0, length: 2 * PPQ, ..Default::default() });
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 1, start: PPQ, length: 2 * PPQ, ..Default::default() });
        let clips = vec![vec![0usize], vec![1usize]];
        let triggers: Vec<Vec<Clip>> = vec![Vec::new(), Vec::new()];
        let zone = vec![0u8, 0];
        let triggered = vec![0u8, 0];
        let groups = rr::automation_groups(&song, 2, &zone, &triggered, &clips, &triggers);
        assert_eq!(groups.groups[1], vec![0, 1]);
        assert_eq!(groups.followers, vec![1, 0]);
        assert!(groups.groups[0].is_empty());
        // triggerSlot: the follower's value goes to its holder's slot
        assert_eq!(rr::trigger_slots(2, &groups.followers, &groups.groups, false, true), vec![1, 1]);
        assert_eq!(rr::trigger_slots(2, &groups.followers, &groups.groups, false, false), vec![-1, -1]);
        // at a tie (both started) the lower automation keeps it; a later start wins
        let at = |tick: f64| rr::automation_value_at(&song, 1, tick, -1.0, &groups.groups, &clips, &triggers);
        assert!((at(0.5 * PPQ as f64) - 0.3).abs() < 1e-6);
        assert!((at(1.5 * PPQ as f64) - 0.8).abs() < 1e-6);
        assert!((at(2.5 * PPQ as f64) - 0.8).abs() < 1e-6); // only the second still plays
    }

    #[test]
    fn midi_routes_reach_plugins_patchers_and_slots_on_the_port() {
        // patcher_midi_out_channel_reaches_patchers_on_its_port (Patcher162Tests.inc) over fake Patcher sources:
        // a MIDI Out on port 4 / channel 2 -> a Patcher taking port 4 (passing it on to port 6, channel 9), a
        // plugin on port 4, a plugin on port 6, and a mixer-slot Patcher on insert 2 taking port 4.
        let mut song = Song::default();
        song.mixer.assign(Song::default_mixer(3));
        let mut midi_out = ChannelDef { instrument: InstrumentKind::MidiOut, ..Default::default() };
        let mut st = lynx_core::midiout::State::new();
        st.port = 4;
        st.channel = 2;
        midi_out.plugin_state = lynx_core::cowvector::CowVector::from_vec(lynx_core::midiout::write(&st));
        song.channels.push(midi_out);
        song.channels.push(ChannelDef { instrument: InstrumentKind::Patcher, ..Default::default() });
        let mut plug6 = ChannelDef { instrument: InstrumentKind::Plugin, ..Default::default() };
        plug6.plugin.midi_in_port = 6;
        song.channels.push(plug6);
        let mut plug4 = ChannelDef { instrument: InstrumentKind::Plugin, ..Default::default() };
        plug4.plugin.midi_in_port = 4;
        song.channels.push(plug4);
        let mut plug_out = ChannelDef { instrument: InstrumentKind::Plugin, ..Default::default() };
        plug_out.plugin.midi_out_port = 7;
        song.channels.push(plug_out);
        let mut plug_in = ChannelDef { instrument: InstrumentKind::Plugin, ..Default::default() };
        plug_in.plugin.midi_in_port = 7;
        song.channels.push(plug_in);
        song.mixer[2].effects.push(EffectSlot { kind: EffectKind::Patcher, ..Default::default() });

        let src = rr::MidiRouteSources {
            patcher_input_ports: &|_| vec![4],
            patcher_outputs_of: &|_doc, pin| {
                if pin == lynx_core::song::values::patch_midi_port_pin(4) {
                    vec![rr::MidiPortRoute { port: 6, midi_channel: 9 }]
                } else {
                    Vec::new()
                }
            },
            patcher_vfx_host_ports: &|_| Vec::new(),
            patcher_midi_effect_rack: &|_| None,
            vfx_state: &|_| None,
            effect_midi_in_port: &|_| -1,
        };
        let routes = rr::build_midi_routes(&song, &src);
        let out = &routes.midi_routes_out[0];
        assert!(out.contains(&rr::MidiRoute { other: 1, port: 4, midi_channel: 2, port_only: false }));
        assert!(out.contains(&rr::MidiRoute { other: 3, port: 4, midi_channel: 2, port_only: false }));
        // the Patcher passes port 4 on to port 6 on channel 9: the plugin there is a target too
        assert!(out.contains(&rr::MidiRoute { other: 2, port: 6, midi_channel: 9, port_only: false }));
        assert_eq!(routes.midi_targets[0], vec![2, 3]); // plugins only (the Patcher is not one)
        assert!(routes.midi_sources[2].contains(&0));
        assert!(routes.has_midi_routes);
        assert_eq!(routes.midi_out_channel[0], 2);
        assert_eq!(routes.dashboard_channels, vec![0]);
        assert_eq!(routes.hardware_midi_port[0], 4);
        assert!(routes.hardware_midi_channels.contains(&0));
        // the mixer-slot Patcher on insert 2 takes port 4
        assert!(routes.has_effect_midi_routes);
        assert_eq!(routes.effect_midi_routes[0], vec![rr::EffectMidiRoute { track: 2, slot: 0, port: 4, midi_channel: 2, port_only: false }]);
        // a plugin's own output port: the plugin whose input port it is, and its hardware port
        assert_eq!(routes.midi_out_targets[4], vec![5]);
        assert!(routes.has_midi_outputs);
        assert_eq!(routes.hardware_midi_port[4], 7);
    }

    #[test]
    fn automation_clips_sort_and_lanes_take_their_clips() {
        use lynx_core::song::links::AutomationLane;
        use lynx_core::song::playlist::PlaylistTrack;
        // round 177b lanes: a lane automation's own clips don't play as clips; a muted automation's do not either
        let mut song = Song::default();
        song.mixer.assign(Song::default_mixer(2));
        song.automations.push(held(fader(1), 0.5, PPQ)); // 0: lane automation, has points
        song.automations.push(held(fader(1), 0.8, PPQ)); // 1: plain peer on the same target
        let mut muted = held(fader(2), 0.2, PPQ);
        muted.muted = true;
        song.automations.push(muted); // 2
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 0, start: 2 * PPQ, length: PPQ, ..Default::default() }); // 0
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 0, start: 0, length: PPQ, ..Default::default() }); // 1
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 0, start: 5 * PPQ, length: PPQ, muted: true, ..Default::default() }); // 2: muted clip
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 2, start: 0, length: PPQ, ..Default::default() }); // 3
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 1, start: 0, length: PPQ, ..Default::default() }); // 4

        let (clips, zone) = rr::build_automation_clips(&song, 3);
        assert_eq!(clips[0], vec![1, 0]); // sorted by start, the muted clip excluded
        assert_eq!(clips[2], vec![3]);
        assert_eq!(zone, vec![0, 0, 0]);

        let mut song = song;
        song.playlist_tracks.push(PlaylistTrack { lanes: vec![AutomationLane { automation: 0, height: 1 }], ..Default::default() });
        let tables = rr::build_automation_tables(&song, 3);
        assert!(tables.clips[0].is_empty()); // the lane took its clips
        assert!(tables.clips[2].is_empty()); // the muted automation drives nothing
        assert_eq!(tables.clips[1], vec![4]);
        assert_eq!(tables.lanes.len(), 1);
        assert_eq!(tables.lanes[0].automation, 0);
        assert_eq!(tables.lanes[0].clip_peers, vec![1]); // the same-target automation that still has clips
        assert!(tables.live.is_empty());
        assert!(!tables.triggers.pattern_triggers);
    }

    #[test]
    fn a_lane_takes_its_follower_peers_holder_slot() {
        // (2496-2506): a lane's peer that is a follower reads the slot that holds its group
        use lynx_core::song::links::AutomationLane;
        use lynx_core::song::playlist::PlaylistTrack;
        let mut song = Song::default();
        song.mixer.assign(Song::default_mixer(3));
        song.automations.push(held(fader(1), 0.3, 2 * PPQ));
        song.automations.push(held(fader(1), 0.8, 2 * PPQ));
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 0, start: 0, length: 2 * PPQ, ..Default::default() });
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 1, start: PPQ, length: 2 * PPQ, ..Default::default() });
        let triggers: Vec<Vec<Clip>> = vec![Vec::new(), Vec::new()];
        let zone = vec![0u8, 0];
        let triggered = vec![0u8, 0];
        let mut clips = vec![vec![0usize], vec![1usize]];
        let groups = rr::automation_groups(&song, 2, &zone, &triggered, &clips, &triggers);
        assert_eq!(groups.groups[1], vec![0, 1]); // automation 1 holds the slot, 0 is the follower

        song.playlist_tracks.push(PlaylistTrack { lanes: vec![AutomationLane { automation: 1, height: 1 }], ..Default::default() });
        let mut triggers2 = triggers.clone();
        let mut triggered2 = triggered.clone();
        let mut lanes = rr::lane_automations(&song, 2, &mut clips, &mut triggers2, &mut triggered2);
        assert_eq!(lanes[0].clip_peers, vec![0]);
        rr::lane_clip_slots(&mut lanes, &groups);
        assert_eq!(lanes[0].clip_slots, vec![(0, 1)]);
    }

    #[test]
    fn binds_drive_their_targets_last_wins() {
        use lynx_core::song::links::{ModKind, Modulator};
        use lynx_core::song::mixer::Vca;
        let mut song = Song::default();
        song.mixer.assign(Song::default_mixer(3));
        song.channels.push(ChannelDef::default()); // 0: Synth
        song.channels.push(ChannelDef { instrument: InstrumentKind::Plugin, ..Default::default() }); // 1
        song.channels.push(ChannelDef { instrument: InstrumentKind::Sampler, ..Default::default() }); // 2
        song.channels.push(ChannelDef { instrument: InstrumentKind::Sytrus, ..Default::default() }); // 3
        song.mixer[1].effects.push(EffectSlot { kind: EffectKind::Plugin, ..Default::default() });
        song.mixer[2].effects.push(EffectSlot::default());
        song.vcas.push(Vca::default());
        song.modulators.push(Modulator { kind: ModKind::Macro, ..Default::default() });
        let tgt = |kind: AutomationTargetKind, index: i32, slot: i32, param: i32| AutomationTarget { kind, index, slot, param };
        let mut binds = rr::AutomationBinds::new(&song);

        assert!(rr::bind_automation_target(&song, &mut binds, 5, &tgt(AutomationTargetKind::ChannelVolume, 0, 0, 0)));
        assert!(rr::bind_automation_target(&song, &mut binds, 6, &tgt(AutomationTargetKind::ChannelVolume, 0, 0, 0)));
        assert_eq!(rr::bound_slot(&song, &binds, &tgt(AutomationTargetKind::ChannelVolume, 0, 0, 0)), 6); // last wins
        assert!(!rr::bind_automation_target(&song, &mut binds, 7, &tgt(AutomationTargetKind::ChannelVolume, 9, 0, 0)));
        assert!(rr::bind_automation_target(&song, &mut binds, 8, &tgt(AutomationTargetKind::ChannelAdjust, 1, 0, 1)));
        assert_eq!(binds.channel_adjust[1], [ -1, 8 ]);
        assert!(!rr::bind_automation_target(&song, &mut binds, 9, &tgt(AutomationTargetKind::ChannelAdjust, 1, 0, 3))); // Mod X offset: not automatable
        assert!(rr::bind_automation_target(&song, &mut binds, 10, &tgt(AutomationTargetKind::MixerVolume, 2, 0, 0)));
        assert!(rr::bind_automation_target(&song, &mut binds, 11, &tgt(AutomationTargetKind::EffectParam, 1, 0, 3)));
        assert_eq!(rr::hosted_slot(&binds, &tgt(AutomationTargetKind::EffectParam, 1, 0, 3)), 11); // a plugin slot's parameter
        assert!(rr::bind_automation_target(&song, &mut binds, 12, &tgt(AutomationTargetKind::EffectParam, 2, 0, 3)));
        assert_eq!(rr::bound_slot(&song, &binds, &tgt(AutomationTargetKind::EffectParam, 2, 0, 3)), 12);
        assert!(rr::bind_automation_target(&song, &mut binds, 13, &tgt(AutomationTargetKind::EffectMix, 1, 0, 0)));
        assert_eq!(binds.effect_mix[1][0], 13);
        assert!(rr::bind_automation_target(&song, &mut binds, 14, &tgt(AutomationTargetKind::Tempo, 0, 0, 0)));
        assert_eq!(binds.tempo_automation, 14);
        // a route's level: the last bind of the same route wins, in place
        assert!(rr::bind_automation_target(&song, &mut binds, 15, &tgt(AutomationTargetKind::MixerSend, 1, 0, 0)));
        assert!(rr::bind_automation_target(&song, &mut binds, 16, &tgt(AutomationTargetKind::MixerSend, 1, 0, 0)));
        assert_eq!(binds.route_autos.len(), 1);
        assert_eq!(rr::bound_slot(&song, &binds, &tgt(AutomationTargetKind::MixerSend, 1, 0, 0)), 16);
        // channelParam: the pitch knob binds the channel's pitch; engines take their own parameters
        assert!(rr::bind_automation_target(&song, &mut binds, 17, &tgt(AutomationTargetKind::ChannelParam, 0, 0, rr::CHANNEL_PITCH_PARAM)));
        assert_eq!(binds.channel_pitch[0], 17);
        assert_eq!(rr::bound_slot(&song, &binds, &tgt(AutomationTargetKind::ChannelParam, 0, 0, rr::CHANNEL_PITCH_PARAM)), 17);
        assert!(rr::bind_automation_target(&song, &mut binds, 18, &tgt(AutomationTargetKind::ChannelParam, 1, 0, 42)));
        assert_eq!(rr::hosted_slot(&binds, &tgt(AutomationTargetKind::ChannelParam, 1, 0, 42)), 18);
        assert!(rr::bind_automation_target(&song, &mut binds, 19, &tgt(AutomationTargetKind::ChannelParam, 2, 0, 3))); // Sampler knob 3
        assert!(rr::bind_automation_target(&song, &mut binds, 20, &tgt(AutomationTargetKind::ChannelParam, 3, 0, 18))); // Sytrus main page
        assert!(rr::bind_automation_target(&song, &mut binds, 21, &tgt(AutomationTargetKind::ChannelParam, 0, 0, 0x2800))); // LYNX Synth knob 0
        assert!(!rr::bind_automation_target(&song, &mut binds, 22, &tgt(AutomationTargetKind::ChannelParam, 0, 0, 9999)));
        assert!(rr::bind_automation_target(&song, &mut binds, 23, &tgt(AutomationTargetKind::VcaLevel, 0, 0, 0)));
        assert_eq!(binds.vca_level[0], 23);
        assert!(rr::bind_automation_target(&song, &mut binds, 24, &tgt(AutomationTargetKind::ModulatorMacro, 0, 0, 0)));
        assert_eq!(binds.mod_feed_macro[0], 24);
        assert!(!rr::bind_automation_target(&song, &mut binds, 25, &tgt(AutomationTargetKind::None, 0, 0, 0)));
        assert!(binds.has_automation);
    }

    #[test]
    fn event_lanes_skip_tempo_and_share_by_target() {
        use lynx_core::song::automation::{PatternEvent, PatternEvents};
        let lane = |target: AutomationTarget, events: Vec<(i64, f32)>| PatternEvents {
            target,
            events: events.into_iter().map(|(tick, value)| PatternEvent { tick, value }).collect(),
        };
        let mut song = Song::default();
        song.mixer.assign(Song::default_mixer(3));
        let mut p0 = Pattern::default();
        p0.events = vec![
            lane(fader(1), vec![(0, 0.5)]),
            lane(AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() }, vec![(0, 0.5)]), // tempo: not driven by events
            lane(fader(1), vec![(0, 1.0)]),
        ];
        let mut p1 = Pattern::default();
        p1.events = vec![
            lane(fader(1), vec![(0, 0.25)]),
            lane(AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, ..Default::default() }, vec![(0, 0.75)]),
            lane(fader(2), vec![]), // empty: skipped
        ];
        song.patterns = vec![p0, p1];
        song.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, start: 2 * PPQ, length: PPQ, ..Default::default() }); // 0
        song.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, start: 0, length: PPQ, ..Default::default() }); // 1
        song.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 1, start: 0, length: PPQ, muted: true, ..Default::default() }); // 2: muted

        assert_eq!(rr::pattern_clips(&song), vec![vec![1, 0], vec![]]);

        let (lanes, shared, next) = rr::event_lanes(&song, 10, 1024);
        assert_eq!(next, 14);
        let got: Vec<(i32, i32, i32, i32)> = lanes.iter().map(|l| (l.pattern, l.lane, l.slot, l.shared)).collect();
        // round 190om: the three fader-1 lanes share the last one's slot (12); the channel-volume lane is unshared
        assert_eq!(got, vec![(0, 0, 10, 12), (0, 2, 11, 12), (1, 0, 12, 12), (1, 1, 13, -1)]);
        assert_eq!(shared, vec![vec![2, 1, 0]]);

        // slots run out at maxAutomations (the two lanes within the cap still share)
        let (lanes, shared, next) = rr::event_lanes(&song, 10, 12);
        assert_eq!(lanes.len(), 2);
        assert_eq!(shared, vec![vec![1, 0]]);
        assert_eq!(lanes[0].shared, 11);
        assert_eq!(next, 12);
    }
}

// ---------------------------------------------------------------- Instruments.cpp switches and gain

mod instruments_tests {
    use crate::instruments as inst;

    #[test]
    fn sampler_gain_law() {
        assert_eq!(inst::sampler_gain(0.0), 1.0);
        assert!((inst::sampler_gain(-6.0206) - 0.5).abs() < 1e-4);
        assert!((inst::sampler_gain(6.0206) - 2.0).abs() < 1e-4);
        // clamped to ±24 dB
        assert_eq!(inst::sampler_gain(100.0), inst::sampler_gain(24.0));
        assert_eq!(inst::sampler_gain(-100.0), inst::sampler_gain(-24.0));
        // a non-finite value is unity
        assert_eq!(inst::sampler_gain(f32::NAN), 1.0);
        assert_eq!(inst::sampler_gain(f32::INFINITY), 1.0);
    }

    #[test]
    fn the_rendering_switches_round_trip() {
        let was = (inst::offline_rendering(), inst::render_in_progress(), inst::hq_for_all_plugins(), inst::sample_accurate_automation(), inst::synth_voice_lanes());
        inst::set_offline_rendering(true);
        inst::set_render_in_progress(true);
        inst::set_hq_for_all_plugins(true);
        inst::set_sample_accurate_automation(false);
        inst::set_synth_voice_lanes(true);
        assert!(inst::offline_rendering() && inst::render_in_progress() && inst::hq_for_all_plugins());
        assert!(!inst::sample_accurate_automation() && inst::synth_voice_lanes());
        inst::set_offline_rendering(was.0);
        inst::set_render_in_progress(was.1);
        inst::set_hq_for_all_plugins(was.2);
        inst::set_sample_accurate_automation(was.3);
        inst::set_synth_voice_lanes(was.4);
    }

    #[test]
    fn host_offsets_are_per_thread() {
        inst::set_host_block_offset(64);
        inst::set_host_latency_shift(8);
        assert_eq!(inst::host_block_offset(), 64);
        assert_eq!(inst::host_latency_shift(), 8);
        std::thread::spawn(|| {
            // another thread starts at zero
            assert_eq!(inst::host_block_offset(), 0);
            assert_eq!(inst::host_latency_shift(), 0);
        })
        .join()
        .unwrap();
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp VCA chains (tests/Mixer177a3Tests.inc)

mod rack_vca_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{fader_gain, MixerTrack, Song, Vca};

    #[test]
    fn vca_chains_follow_members_and_parents() {
        let mut song = Song::default();
        song.mixer.assign(vec![MixerTrack::default(); 7]);
        assert_eq!(rr::vca_gain(&song, 2), 1.0);
        assert!(!rr::vca_muted(&song, 2)); // no VCA: nothing

        song.vcas.push(Vca { name: "Drums".into(), members: vec![2, 3], level: 0.4, ..Default::default() });
        assert_eq!(rr::vca_gain(&song, 2), fader_gain(0.4));
        assert_eq!(rr::vca_gain(&song, 4), 1.0);

        // a parent VCA over the drums: the gains multiply
        song.vcas.push(Vca { name: "All".into(), members: vec![], level: 0.6, ..Default::default() });
        song.vcas[0].parent = 1;
        assert!((rr::vca_gain(&song, 2) - fader_gain(0.4) * fader_gain(0.6)).abs() < 1e-6);

        // mute: through the parent too
        song.vcas[1].muted = true;
        assert!(rr::vca_muted(&song, 2) && rr::vca_muted(&song, 3) && !rr::vca_muted(&song, 4));
        let mut audible = vec![true; 7];
        let chains = rr::apply_vcas(&song, &mut audible);
        assert_eq!(chains[2], vec![0, 1]);
        assert!(!audible[2] && audible[4]);

        // a parent cycle does not hang
        song.vcas[1].muted = false;
        song.vcas[1].parent = 0;
        assert_eq!(rr::vcas_of(&song, 2).len(), 2);
        song.vcas[0].parent = -1;
        song.vcas[1].parent = -1;
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp FL change ticks

mod rack_fl_change_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{
        Automation, AutomationPoint, AutomationTarget, AutomationTargetKind, Clip, ClipKind, Song,
    };

    #[test]
    fn change_ranges_cover_clip_edges_and_moving_segments() {
        let mut song = Song::default();
        song.fl_automation_ppq = 240; // 4 LYNX ticks per FL tick
        song.automations.push(Automation {
            target: AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 0, ..Default::default() },
            points: vec![
                AutomationPoint { tick: 0, value: 0.0, tension: 0.0, mode: 0 },
                AutomationPoint { tick: 960, value: 1.0, tension: 0.0, mode: 0 },
            ]
            .into(),
            ..Default::default()
        });
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 0, start: 0, length: 1920, ..Default::default() });
        let plan = rr::fl_change_plan(&song, 1, &[vec![0]], &[]);
        assert_eq!(plan.fl_tick, 4.0);
        assert_eq!(plan.fl_ppq, 240);
        // the clip's edges (with one tick around each) and the moving segment, merged
        assert_eq!(plan.ranges, vec![(-1, 241), (479, 481)]);

        // a flat segment moves nothing
        song.automations[0].points.edit()[1].value = 0.0;
        let plan = rr::fl_change_plan(&song, 1, &[vec![0]], &[]);
        assert_eq!(plan.ranges, vec![(-1, 1), (479, 481)]);

        // a live source is left out
        song.automations[0].source.track = 1;
        let plan = rr::fl_change_plan(&song, 1, &[vec![0]], &[]);
        assert!(plan.ranges.is_empty());
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp mixer graph

mod rack_graph_tests {
    use crate::rack_render as rr;
    use lynx_core::song::values::MixerSend;
    use lynx_core::song::{ChannelDef, MixerTrack, Song};

    #[test]
    fn the_mixer_graph_routes_and_layers() {
        let mut song = Song::default();
        song.mixer.assign(vec![MixerTrack::default(); 4]);
        song.channels.clear();
        song.mixer[2].to_master = true;
        song.mixer[2].master_level = 0.5;
        song.mixer[2].sends = vec![MixerSend { target: 3, level: 0.25, pre: true }];
        let g = rr::build_mixer_graph(&song, &[]);

        // the Master takes track 2's output
        assert!(g.mixer_inputs[0].iter().any(|i| i.source == 2 && i.level == 0.5));
        // track 3 takes the send: its own delay line, pre-fader, through the pre tap
        let to3 = g.mixer_inputs[3].iter().find(|i| i.source == 2).expect("send");
        assert!(to3.delay == 1 && to3.level == 0.25 && to3.pre && to3.tap >= 0);
        assert_eq!(g.pre_tap[2], to3.tap);
        // the destination sits in a later layer
        assert!(g.depth[3] > g.depth[2]);
        // the Master is never a source in its own input list
        assert!(!g.mixer_inputs[0].iter().any(|i| i.source == 0));
        // a small song splits nothing across threads
        assert!(!g.parallel);

        // a send at 0 still routes when its level knob is automated
        song.mixer[2].sends[0].level = 0.0;
        let g = rr::build_mixer_graph(&song, &[rr::RouteAuto { from: 2, to: 3, slot: 7 }]);
        let to3 = g.mixer_inputs[3].iter().find(|i| i.source == 2).expect("automated send");
        assert_eq!(to3.automation, 7);

        // a muted VCA silences its members
        song.vcas.push(lynx_core::song::Vca { members: vec![2], muted: true, ..Default::default() });
        let g = rr::build_mixer_graph(&song, &[]);
        assert!(!g.mixer_audible[2]);
    }

    #[test]
    fn the_task_graph_orders_sources_first() {
        let mut song = Song::default();
        song.mixer.assign(vec![MixerTrack::default(); 3]);
        song.channels.assign(vec![ChannelDef { mixer_track: 1, ..Default::default() }]);
        song.mixer[1].sends = vec![MixerSend { target: 2, level: 1.0, pre: false }];
        let g = rr::build_mixer_graph(&song, &[]);
        let t = rr::build_task_graph(&song, &g);
        assert!(t.graph_ok);
        assert_eq!(t.graph_channels, 1);
        assert_eq!(t.track_channels[1], vec![0]);
        // the channel is a root, the inserts follow it
        assert_eq!(t.graph_roots[0], 0);
        // serial chain: insert 1's only successor, insert 2, is fed by nothing else
        let insert1 = (t.graph_channels) as usize; // task of track 1 = channels + 1 - 1
        assert_eq!(t.graph_fused[insert1], insert1 as i32 + 1);
        assert_eq!(t.graph_fused_count, 1);

        // a pinned channel keeps the layered path
        song.channels[0].instrument = lynx_core::song::InstrumentKind::Plugin;
        song.channels[0].plugin.threaded = false;
        let g = rr::build_mixer_graph(&song, &[]);
        let t = rr::build_task_graph(&song, &g);
        assert!(!t.graph_ok);
        assert!(t.graph_roots.is_empty());
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp FL cut timing

mod rack_fl_cut_tests {
    use crate::rack_render as rr;

    #[test]
    fn fl_cuts_follow_the_tick_grid() {
        let mut clock = rr::FlTickClock::default(); // not exact: by song position
        let (fl_tick, tps) = (1.0, 0.5);
        assert_eq!(rr::fl_tick_of_piece(&mut clock, fl_tick, 10.0, -1, tps), 10);
        // a new FL tick starts at tick 10, not at 10.5
        assert!(rr::fl_cut_starts_at(&mut clock, fl_tick, &[], 10.0, -1, tps, 2));
        assert!(!rr::fl_cut_starts_at(&mut clock, fl_tick, &[], 10.5, -1, tps, 2));
        // samples from the piece's start to the first sample of tick 12
        assert_eq!(rr::samples_to_fl_tick_at(&mut clock, fl_tick, 10.0, -1, tps, 12), 4);
        // a change range
        let changes = [(5i64, 12i64)];
        assert!(rr::fl_in_range(&mut clock, fl_tick, &changes, 10.0, -1, tps));
        assert!(!rr::fl_in_range(&mut clock, fl_tick, &changes, 2.0, -1, tps));
        assert_eq!(rr::samples_to_fl_cut(&mut clock, fl_tick, &changes, 10.0, -1, tps, 1), 2);
        assert_eq!(rr::samples_to_fl_cut(&mut clock, fl_tick, &changes, 10.0, -1, tps, 2), 2);
        assert_eq!(rr::samples_to_fl_cut(&mut clock, fl_tick, &[], 10.0, -1, tps, 1), 1_000_000_000);

        // the exact clock uses the running sum on the sample grid
        let mut exact = rr::FlTickClock { exact: true, origin: 0, spt: 0.5, ..Default::default() };
        assert_eq!(rr::fl_tick_of_piece(&mut exact, fl_tick, 2.5, 5, tps), 10);
        assert!(rr::fl_cut_starts_at(&mut exact, fl_tick, &[], 2.5, 5, tps, 2));
        assert_eq!(rr::samples_to_fl_tick_at(&mut exact, fl_tick, 2.5, 5, tps, 12), 1);
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp touched / released slots (tests/Issue125)

mod rack_overrides_tests {
    use crate::rack_render as rr;

    #[test]
    fn touched_slots_override_and_release_their_automation() {
        let mut o = rr::SlotOverrides::new();
        assert!(!o.is_slot_overridden(3));
        o.set_overridden_slots(&[3, 5]);
        assert!(o.is_slot_overridden(3) && o.is_slot_overridden(5));
        o.set_value(3, 0.7);
        o.set_value(5, 0.2);
        o.clear_overridden_values();
        assert!(o.value(3).is_nan() && o.value(5).is_nan());
        o.set_overridden_slots(&[]);

        // a moved control stays released until playback starts
        o.set_released_slots(&[4]);
        assert!(o.is_slot_overridden(4));
        o.on_play(true);
        assert!(!o.is_slot_overridden(4));

        // Live's override keeps it released
        o.on_play(false);
        o.set_released_slots(&[4]);
        o.set_keep_released_on_play(true);
        o.on_play(true);
        assert!(o.is_slot_overridden(4));
        o.on_play(false);
    }
}


// ---------------------------------------------------------------- RackRenderer.cpp process times

mod rack_times_tests {
    use crate::rack_render::ProcessTimes;
    use std::sync::atomic::Ordering;

    #[test]
    fn calls_sum_keep_the_longest_and_count_spikes() {
        let t = Box::new(ProcessTimes::new());
        t.add_call(true, 3, 100, 1000); // 200 > 1000? no
        t.add_call(true, 3, 400, 500); // 800 > 500: a spike
        t.add_call(true, 3, 50, 0); // no audio: no spike
        assert_eq!(t.channel_ns[3].load(Ordering::Relaxed), 550);
        assert_eq!(t.channel_longest_ns[3].load(Ordering::Relaxed), 400);
        assert_eq!(t.channel_spikes[3].load(Ordering::Relaxed), 1);
        // out of range is ignored
        t.add_call(true, ProcessTimes::CHANNELS, 1, 1);
        t.add_call(false, ProcessTimes::CHANNELS, 1, 1);
        t.add_call(false, 0, 10, 10);
        assert_eq!(t.effect_ns[0].load(Ordering::Relaxed), 10);
        assert_eq!(t.effect_longest_ns[0].load(Ordering::Relaxed), 10);
        assert_eq!(t.effect_spikes[0].load(Ordering::Relaxed), 1); // 20 > 10: a spike
        t.add_call(false, 0, 10, 10);
        assert_eq!(t.effect_spikes[0].load(Ordering::Relaxed), 2);
    }
}

mod shifter_stock_tests {
    use crate::time_stretch::{shifterstock, ShifterStock};

    #[test]
    fn stock_reserves_takes_and_misses() {
        let stock = ShifterStock::new(44100.0, false);
        assert!(!stock.offline());
        stock.set_reserve(0, 2);
        stock.top_up();
        assert_eq!(stock.ready(0), 2);
        assert!(stock.take(0).is_some());
        assert_eq!(stock.ready(0), 1);
        assert!(stock.take(0).is_some());
        assert_eq!(stock.ready(0), 0);
        assert!(stock.take(0).is_none());
        assert_eq!(stock.missed(), 1);
        assert_eq!(stock.handed_out(), 2);
        // the other kind was not reserved
        assert_eq!(stock.ready(1), 0);
        assert!(stock.max_prime_length(0) > 0);
        assert!(stock.max_clip_prime_length(0) >= stock.max_prime_length(0));
    }

    #[test]
    fn offline_stock_makes_on_demand() {
        let stock = ShifterStock::new(44100.0, true);
        assert!(stock.offline());
        assert!(stock.take(1).is_some());
        assert_eq!(stock.missed(), 0);
        assert_eq!(ShifterStock::kind_of(crate::time_stretch::StretchMethod::Beats), 1);
        assert_eq!(ShifterStock::kind_of(crate::time_stretch::StretchMethod::Tones), 0);
    }

    #[test]
    fn top_up_all_refills_every_live_stock() {
        let stock = ShifterStock::new(44100.0, false);
        stock.set_reserve(1, 1);
        shifterstock::top_up_all();
        assert_eq!(stock.ready(1), 1);
        assert!(shifterstock::planned());
        shifterstock::set_planned(false);
        assert!(!shifterstock::planned());
        shifterstock::set_planned(true);
    }
}

// ---------------------------------------------------------------- AudioToMidi, the Song-writing half
// (tests/AudioToMidi189bTests.inc a2m189b_the_pattern_lands_under_the_clip)

#[test]
fn a2m_pattern_lands_under_the_clip() {
    use crate::audio_to_midi as a2m;
    use lynx_core::song::{ChannelDef, Clip, ClipKind, InstrumentKind, Song, PPQ};
    let mut song = Song::default();
    let audio_channel = ChannelDef {
        name: "loop".to_string(),
        instrument: InstrumentKind::AudioClip,
        sample_path: "/x/loop.wav".to_string(),
        ..ChannelDef::default()
    };
    song.channels.push(audio_channel);
    let clip = Clip {
        kind: ClipKind::Audio,
        channel: 0,
        track: 2,
        start: 4 * PPQ,
        length: 8 * PPQ,
        offset: PPQ, // the clip starts one beat into the file
        ..Clip::default()
    };
    song.playlist.push(clip.clone());
    song.playlist.push(Clip { track: 3, ..Clip::default() });

    // 120 BPM, 44.1 kHz: one beat = 22050 frames
    let timing = a2m::ClipTiming {
        sample_rate: 44100.0,
        frames_per_tick: 22050.0 / PPQ as f64,
        span_frames: 22050.0 * 16.0,
        ..Default::default()
    };
    let first = 22050i64; // the analysed audio starts at the clip's first frame
    let notes = vec![
        a2m::Note { start: 0.0, end: 0.25, key: 60, velocity: 0.5, ..Default::default() },
        a2m::Note { start: 1.0, end: 1.5, key: 64, velocity: 0.9, ..Default::default() },
        a2m::Note { start: -0.6, end: -0.55, key: 70, velocity: 0.5, ..Default::default() },
        a2m::Note { start: 3.9, end: 9.0, key: 67, velocity: 0.5, ..Default::default() },
    ];
    let names = a2m::Names {
        pattern: "loop - Melody".to_string(),
        channel: "loop - Melody".to_string(),
        kick: "Kick".to_string(),
        snare: "Snare".to_string(),
        hat: "Hat".to_string(),
    };
    let place = a2m::Placement::default();
    assert_eq!(a2m::add_clip_pattern(&mut song, 0, "/x/other.wav", a2m::Mode::Melody, &notes, first, &timing, &names, &place), -1);
    let pattern = a2m::add_clip_pattern(&mut song, 0, "/x/loop.wav", a2m::Mode::Melody, &notes, first, &timing, &names, &place);
    assert_eq!(pattern, song.patterns.len() as i32 - 1);
    let p = &song.patterns[pattern as usize];
    assert_eq!(p.name, "loop - Melody");
    assert_eq!(p.notes.size(), 3); // (the one before the clip is left out)
    assert_eq!(p.notes[0].start, 0);
    assert_eq!(p.notes[0].length, PPQ / 2);
    assert_eq!(p.notes[0].key, 60);
    assert_eq!(p.notes[1].start, 2 * PPQ);
    assert_eq!(p.notes[1].length, PPQ);
    assert_eq!(p.notes[2].start, (3.9 * 2.0 * PPQ as f64).round() as i64);
    assert_eq!(p.notes[2].start + p.notes[2].length, 8 * PPQ); // cut at the clip's end
    assert_eq!(song.channels.size(), 2);
    assert_eq!(song.channels[1].instrument, InstrumentKind::Synth);
    assert_eq!(song.channels[1].name, "loop - Melody");
    assert_eq!(p.notes[0].channel, 1);
    // a new track right under the audio clip; the clips below move down
    assert_eq!(song.playlist[1].track, 4);
    let added = song.playlist.back().unwrap();
    assert_eq!(added.kind, ClipKind::Pattern);
    assert_eq!(added.pattern, pattern);
    assert_eq!(added.track, 3);
    assert_eq!(added.start, clip.start);
    assert_eq!(added.length, clip.length);

    // drums: Kick, Snare and Hat channels, one step-long note per hit on the step grid's key
    let hits = vec![
        a2m::Note { start: 0.0, end: 0.06, key: a2m::KICK_KEY, velocity: 1.0, ..Default::default() },
        a2m::Note { start: 0.5, end: 0.56, key: a2m::SNARE_KEY, velocity: 0.8, ..Default::default() },
        a2m::Note { start: 0.75, end: 0.81, key: a2m::HAT_KEY, velocity: 0.5, ..Default::default() },
    ];
    let drums = a2m::add_clip_pattern(&mut song, 0, "/x/loop.wav", a2m::Mode::Drums, &hits, first, &timing, &names, &place);
    assert!(drums >= 0);
    assert_eq!(song.channels.size(), 5);
    assert_eq!(song.channels[2].instrument, InstrumentKind::Kick);
    assert_eq!(song.channels[3].instrument, InstrumentKind::Snare);
    assert_eq!(song.channels[4].instrument, InstrumentKind::Hat);
    let d = &song.patterns[drums as usize];
    assert_eq!(d.notes.size(), 3);
    assert_eq!(d.notes[0].channel, 2);
    assert_eq!(d.notes[1].channel, 3);
    assert_eq!(d.notes[2].channel, 4);
    assert_eq!(d.notes[1].key, 60);
    assert_eq!(d.notes[1].length, lynx_core::song::TICKS_PER_STEP);
    assert_eq!(d.notes[1].start, PPQ);

    // a clip that plays backwards mirrors the times
    let timing = a2m::ClipTiming { backwards: true, ..timing };
    let clip_first = a2m::clip_frames(&clip, &timing, 22050 * 16);
    assert_eq!(clip_first.first, 22050 * 16 - 9 * 22050);
    assert_eq!(clip_first.count, 8 * 22050);
}

// ---------------------------------------------------------------- Comping (tests/Comp177Tests.inc, without takes)

mod comping_tests {
    use crate::comping as comp;
    use lynx_core::song::{Clip, ClipKind, PlaylistTrack, Song};

    fn audio_clip(track: i32, start: i64, length: i64, offset: i64) -> Clip {
        Clip {
            kind: ClipKind::Audio,
            track,
            start,
            length,
            offset,
            channel: 0,
            ..Clip::default()
        }
    }

    /// A comp track 0 with lanes 1..3, all playing the same file region.
    fn comp_song() -> Song {
        let mut song = Song::default();
        song.bpm = 120.0;
        song.playlist_tracks = vec![PlaylistTrack::default(); 4];
        for t in 1..=3 {
            song.playlist_tracks[t].grouped = true;
        }
        song.playlist.push(audio_clip(0, 1000, 900, 2000)); // comp plays take 3
        song.playlist.push(audio_clip(1, 1000, 900, 0));
        song.playlist.push(audio_clip(2, 1000, 900, 1000));
        song.playlist.push(audio_clip(3, 1000, 900, 2000));
        song
    }

    #[test]
    fn groups_crossfade_ticks_and_used_ranges() {
        let song = comp_song();
        let g = comp::group_of(&song, 2);
        assert!(g.valid());
        assert_eq!((g.comp, g.first, g.last), (0, 1, 3));
        assert_eq!(g.lanes(), 3);
        assert!(comp::group_of(&song, 0).is_lane(3));
        assert!(!comp::group_of(&song, 0).is_lane(0));
        assert!(!comp::group_of(&song, 4).valid());
        assert!(!comp::group_of(&song, -1).valid());
        assert_eq!(comp::crossfade_ticks(&song), 10);
        let used = comp::used_ranges(&song, &g);
        assert_eq!(used.len(), 1);
        assert_eq!(used[0].lane, 3);
        assert_eq!((used[0].from, used[0].to), (1000, 1900));
    }

    #[test]
    fn swipe_makes_crossfaded_pieces_and_back() {
        let mut song = comp_song();
        assert!(comp::swipe(&mut song, 1, 1200, 1500));
        let on_track: Vec<Clip> = {
            let mut v: Vec<Clip> = song.playlist.iter().filter(|c| c.track == 0).cloned().collect();
            v.sort_by_key(|c| c.start);
            v
        };
        assert_eq!(on_track.len(), 3);
        assert_eq!((on_track[0].start, on_track[0].end()), (1000, 1205));
        assert_eq!(on_track[0].fade_out, 10);
        assert_eq!(on_track[0].fade_curve, 2);
        assert_eq!((on_track[1].start, on_track[1].end()), (1195, 1505));
        assert_eq!((on_track[1].fade_in, on_track[1].fade_out), (10, 10));
        assert_eq!(on_track[1].fade_curve, 3);
        assert_eq!((on_track[2].start, on_track[2].end()), (1495, 1900));
        assert_eq!(on_track[2].fade_curve, 1);
        // the same swipe again changes nothing
        assert!(!comp::swipe(&mut song, 1, 1200, 1500));
        // another crossfade length re-applies to every switch; 0 = hard cuts
        comp::apply_crossfades(&mut song, 0, 0);
        let mut c: Vec<Clip> = song.playlist.iter().filter(|x| x.track == 0).cloned().collect();
        c.sort_by_key(|x| x.start);
        assert_eq!(c[0].end(), 1200);
        assert_eq!(c[1].start, 1200);
        assert_eq!(c[1].fade_in, 0);
        comp::apply_crossfades(&mut song, 0, 40);
        let mut c: Vec<Clip> = song.playlist.iter().filter(|x| x.track == 0).cloned().collect();
        c.sort_by_key(|x| x.start);
        assert_eq!(c[0].end(), 1220);
        assert_eq!(c[1].start, 1180);
        assert_eq!(c[1].fade_in, 40);
        // the last take over the whole range: back to one piece
        assert!(comp::swipe(&mut song, 3, 1000, 1900));
        let c: Vec<Clip> = song.playlist.iter().filter(|x| x.track == 0).cloned().collect();
        assert_eq!(c.len(), 1);
        // invalid: the comp track itself, an empty range, a track outside any group
        assert!(!comp::swipe(&mut song, 0, 1000, 1200));
        assert!(!comp::swipe(&mut song, 3, 1500, 1500));
        assert!(!comp::swipe(&mut song, 7, 1000, 1200));
    }

    #[test]
    fn crossfade_limits_gaps_and_removal() {
        let mut song = comp_song();
        // a 4-tick piece gets at most a 2-tick crossfade on each side
        assert!(comp::swipe(&mut song, 1, 1300, 1304));
        let mut c: Vec<Clip> = song.playlist.iter().filter(|x| x.track == 0).cloned().collect();
        c.sort_by_key(|x| x.start);
        assert_eq!(c.len(), 3);
        assert_eq!((c[1].fade_in, c[1].fade_out), (4, 4));
        assert_eq!((c[1].start, c[1].end()), (1298, 1306));

        // a lane with a gap: the comp is cleared where the lane has no take
        let mut song = comp_song();
        for clip in song.playlist.edit() {
            if clip.track == 1 {
                clip.length = 300; // take 1 = [1000, 1300)
            }
        }
        assert!(comp::swipe(&mut song, 1, 1200, 1500));
        let mut c: Vec<Clip> = song.playlist.iter().filter(|x| x.track == 0).cloned().collect();
        c.sort_by_key(|x| x.start);
        assert_eq!(c.len(), 3);
        assert_eq!((c[1].start, c[1].end()), (1195, 1300));
        assert_eq!(c[1].fade_out, 0);
        assert_eq!(c[2].start, 1500);
        assert_eq!(c[2].fade_in, 0);

        // removeCrossfades puts the switches back at their centres
        comp::remove_crossfades(&mut song, 0);
        for clip in song.playlist.iter().filter(|x| x.track == 0) {
            assert_eq!(clip.fade_curve & 3, 0);
        }
    }

    #[test]
    fn audition_check_and_flatten() {
        let mut song = comp_song();
        comp::set_audition(&mut song, 2);
        let before = comp::auditioned_track(&song);
        assert_eq!(before.lane, 2);
        song.playlist_tracks[2].name = "renamed".to_string();
        comp::check_audition(&mut song, &before);
        assert_eq!(song.audition_lane, -1);
        comp::set_audition(&mut song, 1);
        assert_eq!(song.audition_comp, 0);
        comp::set_audition(&mut song, -1);
        assert_eq!(song.audition_lane, -1);

        assert!(comp::can_comp(&song, 0));
        assert!(!comp::is_comp(&song, 0));
        assert!(comp::flatten(&mut song, 0));
        assert_eq!(song.playlist_tracks.len(), 1);
        assert!(song.playlist.iter().all(|c| c.track == 0));
    }

    #[test]
    fn comp_takes_makes_a_comp_track() {
        let mut song = comp_song();
        let comp_track = comp::comp_takes(&mut song, 0);
        assert_eq!(comp_track, 0);
        assert!(song.playlist_tracks[0].comp_track);
        assert_eq!(song.playlist_tracks[0].name, "Track 1 comp");
        for k in 1..=3 {
            assert!(
                song.playlist_tracks.iter().any(|t| t.name == format!("Track 1 (take {k})")),
                "take {k} named"
            );
        }
        assert!(comp::is_take_lane(&song, 2));
        assert!(comp::is_comp(&song, 0));
        // the lanes are muted
        assert!(song.playlist.iter().filter(|c| c.track > 0).all(|c| c.muted));
    }
}

mod rack_render_slices_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{ChannelDef, MixerTrack, Song};

    fn two_track_song() -> Song {
        let mut song = Song::default();
        song.mixer.assign(vec![MixerTrack::default(), MixerTrack::default()]);
        let mut ch = ChannelDef::default();
        ch.mixer_track = 1;
        song.channels.assign(vec![ch]);
        song
    }

    #[test]
    fn render_channel_fills_buffer_and_marks_silent() {
        let song = two_track_song();
        let mut core = rr::RackCore::default();
        core.buffers_for(&song, 16);
        let mut called = 0;
        core.render_channel(&song, 0, 16, 0, &mut |c, gl, gr, l, r| {
            called += 1;
            assert_eq!(c, 0);
            assert!(gl > 0.0 && gr > 0.0);
            for i in 0..l.len() { l[i] = 0.5; r[i] = -0.25; }
            true
        });
        assert_eq!(called, 1);
        assert_eq!(core.channel_silent[0], 0);
        let l = core.buffers.channel_buffer(0, 0).unwrap();
        let r = core.buffers.channel_buffer(0, 1).unwrap();
        assert_eq!(l[0], 0.5);
        assert_eq!(r[0], -0.25);

        // a silent render marks the channel silent
        core.render_channel(&song, 0, 8, 0, &mut |_c, _gl, _gr, _l, _r| false);
        assert_eq!(core.channel_silent[0], 1);
    }

    #[test]
    fn sum_channels_into_sums_routed_non_silent_channels() {
        let song = two_track_song();
        let mut core = rr::RackCore::default();
        core.buffers_for(&song, 8);
        // channel 0 -> track 1
        core.channel_silent[0] = 0;
        let base_l = 0 * 2 * rr::CHUNK_CAPACITY;
        let base_r = (0 * 2 + 1) * rr::CHUNK_CAPACITY;
        for i in 0..8 { core.buffers.channel[base_l + i] = 0.2; core.buffers.channel[base_r + i] = 0.1; }
        core.sum_channels_into(&song, 1, 1, 8);
        let tl = core.buffers.raw_track(1, 0, 0).unwrap();
        let tr = core.buffers.raw_track(1, 1, 0).unwrap();
        assert!((tl[0] - 0.2).abs() < 1e-6);
        assert!((tr[0] - 0.1).abs() < 1e-6);
        // silent channel contributes nothing
        core.channel_silent[0] = 1;
        core.buffers.mix.fill(0.0);
        core.sum_channels_into(&song, 1, 1, 8);
        let tl = core.buffers.raw_track(1, 0, 0).unwrap();
        assert_eq!(tl[0], 0.0);
    }

    #[test]
    fn pull_inputs_pulls_source_track_signal() {
        let mut song = two_track_song();
        // route track 1 -> master
        song.mixer[1].master_level = 0.5;
        let graph = rr::build_mixer_graph(&song, &[]);
        let mut core = rr::RackCore::default();
        core.buffers_for(&song, 8);
        // put signal on track 1 mix
        let frames = core.buffers.frames as usize;
        let src = 1usize * 2 * frames;
        for i in 0..8 { core.buffers.mix[src + i] = 1.0; core.buffers.mix[src + frames + i] = -1.0; }
        core.track_active[1] = 1; // active
        core.pull_inputs(&graph, 0, 8);
        let ml = core.buffers.raw_track(0, 0, 0).unwrap();
        let mr = core.buffers.raw_track(0, 1, 0).unwrap();
        assert!((ml[0] - 0.5).abs() < 1e-6);
        assert!((mr[0] + 0.5).abs() < 1e-6);
        // inactive source contributes nothing
        core.buffers.mix[0..2*frames].fill(0.0);
        core.track_active[1] = 0;
        core.pull_inputs(&graph, 0, 8);
        let ml = core.buffers.raw_track(0, 0, 0).unwrap();
        assert_eq!(ml[0], 0.0);
    }
}

// ---------------------------------------------------------------- RackRenderer.cpp cut groups (tests/RenderAhead190gqTests.inc)

mod rack_cut_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{ChannelDef, InstrumentKind, Song};

    #[test]
    fn fl_cut_groups_skip_fl_generators_and_plugins() {
        // FL's native generators and hosted plugins are not cut; the rest are (FL renders them the same either way)
        assert!(!rr::fl_cuts_it(InstrumentKind::Plugin));
        assert!(!rr::fl_cuts_it(InstrumentKind::Sytrus));
        assert!(!rr::fl_cuts_it(InstrumentKind::Fpc));
        assert!(!rr::fl_cuts_it(InstrumentKind::KeplerExo));
        assert!(rr::fl_cuts_it(InstrumentKind::Synth));
        assert!(rr::fl_cuts_it(InstrumentKind::Sampler));
        assert!(rr::fl_cuts_it(InstrumentKind::AudioClip));

        let mut song = Song::default();
        let mut ch = |cut_group: i32, cut_by: i32, instrument: InstrumentKind| ChannelDef {
            cut_group,
            cut_by,
            instrument,
            ..Default::default()
        };
        song.channels.assign(vec![
            ch(7, 0, InstrumentKind::Synth),                    // 0: cuts group 7
            ch(0, 7, InstrumentKind::Synth),                    // 1: cut by 7
            ch(0, 7, InstrumentKind::Plugin),                   // 2: cut by 7, but a plugin: spared
            ch(8, 8, InstrumentKind::Synth),                    // 3: self-group
        ]);
        let targets = rr::cut_targets(&song);
        assert_eq!(targets[0], vec![1]);
        assert!(targets[1].is_empty() && targets[2].is_empty());
        assert_eq!(targets[3], vec![3]); // self-cut included
        assert!(rr::has_cut_groups(&song));

        // cut-others-only: the pad that plays spares itself (round 190fe)
        song.channels[3].cut_others_only = true;
        let targets = rr::cut_targets(&song);
        assert!(targets[3].is_empty());
    }

    #[test]
    fn automated_values_and_knob_cents() {
        let values = [f32::NAN, 0.25, 0.75];
        assert_eq!(rr::automated(&values, -1, 0.5), 0.5);
        assert_eq!(rr::automated(&values, 0, 0.5), 0.5); // unevaluated: the base
        assert_eq!(rr::automated(&values, 1, 0.5), 0.25);
        assert_eq!(rr::automated(&values, 9, 0.5), 0.5); // out of range: the base
        assert_eq!(rr::automation_value_for_check(&values, 2), 0.75);
        assert!(rr::automation_value_for_check(&values, -1).is_nan());
        assert!(rr::automation_value_for_check(&values, rr::MAX_AUTOMATIONS as i32).is_nan());

        let mut song = Song::default();
        let mut c = ChannelDef::default();
        c.sampler.pitch = 0.25;
        song.channels.assign(vec![c]);
        // no pitch automation: the knob's own cents
        assert_eq!(rr::channel_knob_cents(&song, 0, -1, false, &values), 25.0);
        assert_eq!(rr::channel_knob_cents(&song, 0, 0, true, &values), 25.0); // NaN value: own cents
        // with a value: (the channel's shift + the knob value's semitones) in cents
        let want = (lynx_core::song::channel_pitch_shift(&song.channels[0])
            + lynx_core::song::channel_pitch_semitones(0.75))
            * 100.0;
        assert_eq!(rr::channel_knob_cents(&song, 0, 2, true, &values), want);
        // no such channel
        assert_eq!(rr::channel_knob_cents(&song, 7, -1, false, &values), 0.0);
    }

    #[test]
    fn render_taps_copy_only_wanted_fitting_blocks() {
        let mut taps = rr::RenderTaps::new(4, 2);
        taps.wanted[1] = 1;
        assert!(taps.wants(1) && !taps.wants(0) && !taps.wants(-1) && !taps.wants(2));
        rr::copy_to_render_tap(&mut taps, 1, &[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0], 1);
        assert_eq!(taps.data[1], vec![0.0, 1.0, 2.0, 3.0, 0.0, 4.0, 5.0, 6.0]);
        // not wanted / not fitting: nothing copied
        rr::copy_to_render_tap(&mut taps, 0, &[9.0; 2], &[9.0; 2], 0);
        rr::copy_to_render_tap(&mut taps, 1, &[9.0; 3], &[9.0; 3], 2);
        rr::copy_to_render_tap(&mut taps, 1, &[9.0], &[9.0], -1);
        assert_eq!(taps.data[0], vec![0.0; 8]);
        assert_eq!(taps.data[1], vec![0.0, 1.0, 2.0, 3.0, 0.0, 4.0, 5.0, 6.0]);
        assert_eq!(taps.left(1).unwrap(), &[0.0, 1.0, 2.0, 3.0]);
        assert_eq!(taps.right(1).unwrap(), &[0.0, 4.0, 5.0, 6.0]);
        assert!(taps.left(9).is_none());
    }
}

// ---------------------------------------------------------------- RenderAhead.cpp partition + probe (tests/RenderAhead190gqTests.inc)

mod render_ahead_partition_tests {
    use crate::render_ahead::{self as ra, ProbeState};
    use crate::rack_render as rr;
    use lynx_core::song::{ChannelDef, EffectSlot, InstrumentKind, MixerTrack, Song};
    use lynx_core::song::values::MixerSend;
    use std::sync::atomic::Ordering;

    /// The C++ test's song in miniature: six channels into four inserts and the Master, a side-chain and sends.
    fn make_song() -> Song {
        let mut song = Song::default();
        song.mixer.assign(vec![MixerTrack::default(); 6]);
        song.mixer[5].input_channel = 0; // an insert with an audio input: live
        let mut comp = EffectSlot::default();
        comp.sidechain = 3;
        song.mixer[2].effects.push(comp);
        song.mixer[3].sends = vec![
            MixerSend { target: 4, level: 0.6, pre: false },
            MixerSend { target: 2, level: 0.3, pre: true },
        ];
        let tracks = [1, 2, 3, 4, 0, 1];
        song.channels.assign(
            tracks
                .iter()
                .map(|&t| ChannelDef { mixer_track: t, ..Default::default() })
                .collect::<Vec<_>>(),
        );
        song
    }

    fn partition(song: &Song, live_channels: &[i32]) -> Option<ra::renderahead::Partition> {
        let graph = rr::build_mixer_graph(song, &[]);
        ra::renderahead::partition_of(song, &graph, &ra::renderahead::Block::new(), live_channels, &[], |_| false)
    }

    #[test]
    fn partition_keeps_the_live_path_real_time() {
        let song = make_song();
        // nothing played live: the Master and the input insert only are real-time
        let p = partition(&song, &[]).expect("worth rendering ahead");
        assert_eq!(p.ahead_track[0], 0);
        assert_eq!(p.ahead_track[5], 0);
        assert_eq!(p.ahead_track[1..5], [1, 1, 1, 1]);
        assert_eq!(p.ahead_channel[4], 1); // a channel straight to the Master: ahead, on the boundary
        assert!(p.live_split.slots >= 1);

        // channel 2 played live: it, insert 3 and all it feeds stay real-time; insert 1 doesn't
        let p = partition(&song, &[2]).expect("worth rendering ahead");
        assert_eq!(p.ahead_channel[2], 0);
        assert_eq!(p.ahead_track[3], 0);
        assert_eq!(p.ahead_track[4], 0);
        assert_eq!(p.ahead_track[2], 0);
        assert_eq!(p.ahead_channel[0], 1);
        assert_eq!(p.ahead_channel[5], 1);
        assert_eq!(p.ahead_track[1], 1);
        assert_eq!(p.ahead_channel[1], 1); // into insert 2: ahead, a boundary channel

        // a cut group ties channels together: channel 0 cut by channel 2 follows it live
        let mut cut = make_song();
        cut.channels[0].cut_group = 7;
        cut.channels[2].cut_by = 7;
        let p = partition(&cut, &[2]).expect("worth rendering ahead");
        assert_eq!(p.ahead_channel[0], 0);
        assert_eq!(p.ahead_track[1], 0);

        // everything live: nothing to render ahead
        assert!(partition(&song, &[0, 1, 2, 3, 4, 5]).is_none());
    }

    #[test]
    fn plugin_midi_out_ties_source_and_target() {
        let mut song = make_song();
        song.channels[0].instrument = InstrumentKind::Plugin;
        song.channels[0].plugin.midi_out_port = 3;
        song.channels[1].instrument = InstrumentKind::Plugin;
        song.channels[1].plugin.midi_in_port = 3;
        // the target played live: the source plugin follows it into the live part
        let p = partition(&song, &[1]).expect("worth rendering ahead");
        assert_eq!(p.ahead_channel[1], 0);
        assert_eq!(p.ahead_channel[0], 0);
    }

    #[test]
    fn probe_account_measures_off_then_on_and_decides() {
        let mut ahead = ra::RenderAhead::default();
        ahead.set_sample_rate(1000.0);
        // a heavy block puts the load average over the trigger; the next account starts the probe
        ahead.note_load(0.8e9, 1000, true);
        ahead.account(2.0e10, 0.0, 10_000, true, 7, 0.5, 0);
        assert_eq!(ahead.probe_state(), ProbeState::Off);
        assert_eq!(ahead.stats.probes.load(Ordering::Relaxed), 1);
        assert!(!ahead.render_ahead_allowed());

        // 3 s off, overrunning at 0.6 of a core
        for _ in 0..3 {
            ahead.account(2.0e9, 0.6e9, 1000, true, 7, 0.5, 0);
        }
        assert_eq!(ahead.probe_state(), ProbeState::On);
        assert!(ahead.render_ahead_allowed());

        // the "on" window engaged, at 0.3 of a core with no overruns: round 1 ends, off again cleanly
        assert!(ahead.engage(ra::renderahead::Partition::default(), 64, 512));
        for _ in 0..3 {
            ahead.account(0.1e9, 0.3e9, 1000, true, 7, 0.5, 0);
        }
        assert_eq!(ahead.probe_state(), ProbeState::Off);
        assert!(ahead.drain_requested());
        ahead.disengage(false);
        assert!(!ahead.drain_requested());

        // round 2: off, then on again
        for _ in 0..3 {
            ahead.account(2.0e9, 0.6e9, 1000, true, 7, 0.5, 0);
        }
        assert_eq!(ahead.probe_state(), ProbeState::On);
        assert!(ahead.engage(ra::renderahead::Partition::default(), 64, 512));
        for _ in 0..3 {
            ahead.account(0.1e9, 0.3e9, 1000, true, 7, 0.5, 0);
        }
        // the verdict: less CPU, no more overruns: kept on, probe figures published
        assert_eq!(ahead.probe_state(), ProbeState::DecidedOn);
        assert_eq!(ahead.stats.kept_on.load(Ordering::Relaxed), 1);
        assert_eq!(ahead.stats.kept_off.load(Ordering::Relaxed), 0);
        assert!((ahead.stats.probe_cpu_off() - 60.0).abs() < 1e-3);
        assert!((ahead.stats.probe_cpu_on() - 30.0).abs() < 1e-3);
        assert!(ahead.stats.probe_over_off() > 0.0);
        assert_eq!(ahead.stats.probe_over_on(), 0.0);

        // a project change ends the verdict at once (and asks for a drain while engaged)
        ahead.account(0.1e9, 0.1e9, 1000, true, 99, 0.5, 0);
        assert_eq!(ahead.probe_state(), ProbeState::None);
        assert!(ahead.drain_requested());
    }

    #[test]
    fn probe_on_window_that_cannot_start_decides_off() {
        let mut ahead = ra::RenderAhead::default();
        ahead.set_sample_rate(1000.0);
        ahead.note_load(0.8e9, 1000, true);
        ahead.account(2.0e10, 0.0, 10_000, true, 7, 0.5, 0);
        for _ in 0..3 {
            ahead.account(2.0e9, 0.6e9, 1000, true, 7, 0.5, 0);
        }
        assert_eq!(ahead.probe_state(), ProbeState::On);
        // never engaged: past warm-up + 1 s it is decided off
        ahead.account(0.1e9, 0.1e9, 1000, true, 7, 0.5, 0);
        assert_eq!(ahead.probe_state(), ProbeState::On);
        ahead.account(0.1e9, 0.1e9, 1000, true, 7, 0.5, 0);
        assert_eq!(ahead.probe_state(), ProbeState::DecidedOff);
        assert_eq!(ahead.stats.kept_off.load(Ordering::Relaxed), 1);
        assert!(!ahead.render_ahead_allowed());
        // always-engage bypasses the probe entirely (account does nothing)
        ahead.set_always_engage(true);
        ahead.account(2.0e10, 0.0, 10_000, true, 7, 0.5, 0);
        assert_eq!(ahead.probe_state(), ProbeState::DecidedOff);
        assert!(ahead.render_ahead_allowed());
    }

    #[test]
    fn load_average_spike_and_backoff_window() {
        let mut ahead = ra::RenderAhead::default();
        ahead.set_sample_rate(1000.0);
        // 1 s at 0.8 load: average 0.8, spike latched (0.8 >= engageSpike)
        ahead.note_load(0.8e9, 1000, true);
        assert!((ahead.load_average() - 0.8).abs() < 1e-9);
        assert!(ahead.spiked());
        // a quiet second settles the average to 0 and clears the spike (0 < engageLoad/2)
        ahead.note_load(0.0, 1000, true);
        assert!((ahead.load_average()).abs() < 1e-9);
        assert!(!ahead.spiked());
        // not playing: the average still moves, but no spike is latched
        ahead.note_load(10.0e9, 1000, false);
        assert!((ahead.load_average() - 10.0).abs() < 1e-9);
        assert!(!ahead.spiked());

        // back-off: only a decided-on probe backs off, and only on a window that mostly waited
        assert!(!ahead.backoff_window_tick(1000, 0.0));
        ahead.set_backoff(2.0, 7);
        assert_eq!(ahead.backoff_tick(1000, true, 7), 1.0);
        assert_eq!(ahead.backoff_tick(1000, true, 8), 0.0); // the project changed: up again
        assert!(ahead.render_ahead_needed() == ahead.render_ahead_allowed());

        // drive the probe to decidedOn cheaply via the public account path is long;
        // here the window counters themselves: waits over the share reset the window
        for _ in 0..3 {
            ahead.note_window_wait();
        }
        let backed = ahead.backoff_window_tick(1000, 0.0);
        assert!(!backed); // probe is None: no back-off (the probe measures its own "on" window)
        assert_eq!(ahead.stats.backoffs.load(Ordering::Relaxed), 0);
    }
}

// ---------------------------------------------------------------- hardware outputs (tests/HwOut156Tests.inc)

mod rack_hw_feed_tests {
    use crate::rack_render as rr;
    use lynx_core::song::project::{ClipGrid, OutputMode, OUTPUT_DEFAULT};
    use lynx_core::song::{InputMonitor, Song};

    fn hw_song() -> Song {
        // HwOut156Tests.inc (hwout_renderer_feeds_buses_and_master): inserts 2,3,4 monitor live
        // inputs to outputs 3 (mono sum), 3 (mono left) and 5-6 (stereo)
        let mut song = Song::default();
        song.mixer.assign(Song::default_mixer(5));
        song.channels.assign(vec![]);
        for t in 2..5 {
            song.mixer[t].monitor = InputMonitor::On;
        }
        song.mixer[2].input_channel = 0; // stereo input 1-2
        song.mixer[2].output_channel = 2; // -> Out 3, mono sum
        song.mixer[2].output_mode = OutputMode::MonoSum;
        song.mixer[3].input_channel = 2; // mono input 3
        song.mixer[3].input_stereo = false;
        song.mixer[3].output_channel = 2; // -> Out 3 too, left only (adds)
        song.mixer[3].output_mode = OutputMode::MonoLeft;
        song.mixer[4].input_channel = 0; // -> Out 5 - Out 6 (stereo)
        song.mixer[4].output_channel = 4;
        song
    }

    fn live_input<'a>(a: &'a [f32], b: &'a [f32], c: &'a [f32]) -> rr::LiveInput<'a> {
        rr::LiveInput { channels: vec![Some(a), Some(b), Some(c)], num_channels: 3, armed: vec![false; 5], recording: false, linear_song: false }
    }

    fn drain(hw: &mut rr::HardwareOutput, outs: &mut [Vec<f32>]) {
        let n_outs = outs.len();
        let mut ptrs: Vec<&mut [f32]> = outs.iter_mut().map(|o| &mut o[..]).collect();
        hw.drain_into(&mut ptrs, n_outs, |ch| if ch < 5 { ch } else { -1 }, 256);
    }

    fn run(core: &mut rr::RackCore, song: &Song, state: &mut rr::RackState, live: &rr::LiveInput, hw: &mut rr::HardwareOutput, l: &mut [f32], r: &mut [f32]) {
        let graph = rr::build_mixer_graph(song, &[]);
        core.process_hardware(song, &graph, state, l.len() as i32, l, r, Some(live), false, Some(hw), &mut |_, _, _, _, _| false);
    }

    #[test]
    fn hwout_renderer_feeds_buses_and_master() {
        // tests/HwOut156Tests.inc (hwout_renderer_feeds_buses_and_master)
        let mut song = hw_song();
        let mut state = rr::RackState::build_no_latency(&song, None);
        assert_eq!(state.hw_routes.len(), 3);
        assert!(state.hw_routes.iter().all(|route| route.delay.is_none())); // no latency anywhere
        assert_eq!((state.hw_routes[0].track, state.hw_routes[0].channel, state.hw_routes[0].mode), (2, 2, OutputMode::MonoSum));
        assert_eq!((state.hw_routes[1].track, state.hw_routes[1].channel, state.hw_routes[1].mode), (3, 2, OutputMode::MonoLeft));
        assert_eq!((state.hw_routes[2].track, state.hw_routes[2].channel), (4, 4));

        let mut core = rr::RackCore::default();
        let mut hw = rr::HardwareOutput::new();
        let (a, b, c) = (vec![0.25f32; 256], vec![-0.5f32; 256], vec![0.75f32; 256]);
        let live = live_input(&a, &b, &c);
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        let mut outs: Vec<Vec<f32>> = (0..6).map(|_| vec![0.0; 256]).collect();

        // not active (no device / an export): nothing reaches the buses
        run(&mut core, &song, &mut state, &live, &mut hw, &mut l, &mut r);
        drain(&mut hw, &mut outs);
        assert_eq!(outs[2][100], 0.0);

        hw.active = true;
        run(&mut core, &song, &mut state, &live, &mut hw, &mut l, &mut r);
        // the inserts still reach the Master (the output target is a parallel path)
        assert!((l[100] - (0.25 + 0.75 + 0.25)).abs() < 1e-3, "master L = {}", l[100]);
        drain(&mut hw, &mut outs);
        assert!((outs[2][100] - ((0.25 - 0.5) * 0.5 + 0.75)).abs() < 1e-3, "Out 3 = {}", outs[2][100]); // sum of 2 + left of 3
        assert!((outs[4][100] - 0.25).abs() < 1e-3, "Out 5 = {}", outs[4][100]); // pair 5-6: left on Out 5
        assert_eq!(outs[5][100], 0.0); // missing Out 6 dropped
        assert_eq!(outs[0][100], 0.0);
        assert_eq!(outs[1][100], 0.0);

        // the buses were cleared: a second drain adds nothing
        drain(&mut hw, &mut outs);
        assert!((outs[4][100] - 0.25).abs() < 1e-3);

        // a muted insert sends nothing to its output either (past the fader ramp)
        song.mixer[4].muted = true;
        let mut muted = rr::RackState::build_no_latency(&song, Some(&state));
        for _ in 0..12 {
            run(&mut core, &song, &mut muted, &live, &mut hw, &mut l, &mut r);
            outs[4].fill(0.0);
            drain(&mut hw, &mut outs);
        }
        assert!(outs[4][100].abs() < 1e-6, "muted Out 5 = {}", outs[4][100]);

        // a target past the buses is ignored, not a crash
        song.mixer[2].output_channel = 200;
        let far = rr::RackState::build_no_latency(&song, Some(&muted));
        assert_eq!(far.hw_routes.len(), 2);
        assert!(hw.bus(64, 0, 1).is_none() && hw.bus(0, rr::HardwareOutput::CAPACITY, 1).is_none());
        hw.clear();
    }

    #[test]
    fn hwout_routing_math() {
        // tests/HwOut156Tests.inc (hwout_routing_math): the addToOutput law behind the feed
        let (l, r) = ([0.5f32, 1.0], [-0.5f32, 0.25]);
        let (mut a, mut b) = ([0.0f32; 2], [0.0f32; 2]);
        rr::add_to_output(Some(&l), Some(&r), OutputMode::Stereo, Some(&mut a), Some(&mut b));
        assert_eq!(a, [0.5, 1.0]);
        assert_eq!(b, [-0.5, 0.25]);

        a = [0.0; 2];
        rr::add_to_output(Some(&l), Some(&r), OutputMode::MonoSum, Some(&mut a), None);
        assert_eq!(a[0], 0.0);
        assert!((a[1] - 0.625).abs() < 1e-7); // (L+R)/2

        a = [0.0; 2];
        rr::add_to_output(Some(&l), Some(&r), OutputMode::MonoLeft, Some(&mut a), None);
        assert_eq!(a, [0.5, 1.0]);
        rr::add_to_output(Some(&l), Some(&r), OutputMode::MonoRight, Some(&mut a), None); // adds, never overwrites
        assert_eq!(a[0], 0.0);
        assert_eq!(a[1], 1.25);

        let (c, mut m) = ([0.3f32], [0.0f32]); // a centred mono source keeps its level on mono sum
        rr::add_to_output(Some(&c), Some(&c), OutputMode::MonoSum, Some(&mut m), None);
        assert!((m[0] - 0.3).abs() < 1e-7);

        rr::add_to_output(None, Some(&r), OutputMode::Stereo, Some(&mut a), Some(&mut b)); // no crash
        rr::add_to_output(Some(&l), Some(&r), OutputMode::Stereo, None, None);
        assert_eq!(a[1], 1.25);
    }

    #[test]
    fn hw_route_delay_lines_up_with_the_master() {
        // RackState::buildPdc: length = pdc.total - outLat[track], only when compensated
        let mut song = hw_song();
        let mut state = rr::RackState::build(&song, None, 4, &[0, 0, 0, 0, 0]);
        assert!(state.hw_routes.iter().all(|r| r.delay.as_ref().map(|d| d.length()) == Some(4)));
        song.mixer[2].compensate_master_latency = false;
        state = rr::RackState::build(&song, Some(&state), 4, &[0, 0, 0, 0, 0]);
        assert!(state.hw_routes[0].delay.is_none()); // uncompensated: no line (FL)
        assert!(state.hw_routes[1].delay.as_ref().map(|d| d.length()) == Some(4));

        // the feed: constant input lands on the bus `delay` samples late
        let mut song2 = hw_song();
        song2.mixer[2].output_channel = 0;
        song2.mixer[2].output_mode = OutputMode::Stereo;
        song2.mixer[3].output_channel = -1;
        song2.mixer[4].output_channel = -1;
        let mut state2 = rr::RackState::build(&song2, None, 4, &[0, 0, 0, 0, 0]);
        assert_eq!(state2.hw_routes.len(), 1);
        let mut core = rr::RackCore::default();
        let mut hw = rr::HardwareOutput::new();
        hw.active = true;
        let (a, b, c) = (vec![1.0f32; 8], vec![1.0f32; 8], vec![0.0f32; 8]);
        let live = rr::LiveInput { channels: vec![Some(&a[..]), Some(&b[..]), Some(&c[..])], num_channels: 3, armed: vec![false; 5], recording: false, linear_song: false };
        let (mut l, mut r) = (vec![0.0f32; 8], vec![0.0f32; 8]);
        let mut outs: Vec<Vec<f32>> = (0..2).map(|_| vec![0.0; 8]).collect();
        run(&mut core, &song2, &mut state2, &live, &mut hw, &mut l, &mut r);
        let mut ptrs: Vec<&mut [f32]> = outs.iter_mut().map(|o| &mut o[..]).collect();
        hw.drain_into(&mut ptrs, 2, |ch| ch, 8);
        assert_eq!(outs[0][..4], [0.0; 4]);
        assert_eq!(outs[0][4..], [1.0; 4]);
        assert_eq!(outs[1][4..], [1.0; 4]);
    }

    #[test]
    fn hw_cue_routes_only_when_the_cue_out_is_separate() {
        // SessionMixer.h cueActive + RackState::buildPdc's cue routes (round 190nc)
        let mut song = hw_song();
        song.mixer[2].cue = true;
        song.clip_grid = Some(ClipGrid::default());
        // Cue Out on the Main pair: cue mode is not active, no cue route
        song.clip_grid.as_mut().unwrap().cue.cue_mode = true;
        song.clip_grid.as_mut().unwrap().cue.out = OUTPUT_DEFAULT;
        assert!(!rr::cue_active(&song, rr::HW_MAX_CHANNELS));
        let state = rr::RackState::build_no_latency(&song, None);
        assert!(state.hw_routes.iter().all(|r| !r.cue));
        // Cue Out separate (Out 9-10): the cued track also routes there
        song.clip_grid.as_mut().unwrap().cue.out = 8;
        assert!(rr::cue_active(&song, rr::HW_MAX_CHANNELS));
        let state = rr::RackState::build(&song, None, 3, &[0, 0, 0, 0, 0]);
        let cue_route = state.hw_routes.iter().find(|r| r.cue).expect("cue route");
        assert_eq!((cue_route.track, cue_route.channel), (2, 8));
        assert_eq!(cue_route.delay.as_ref().map(|d| d.length()), Some(3)); // cue lines always line up
    }

    #[test]
    fn input_monitored_and_channels_follow_the_cxx() {
        // LiveInput.h: inputMonitored / inputChannelsOf
        use lynx_core::song::MixerTrack;
        assert!(!rr::input_monitored(InputMonitor::Off, true, false, false));
        assert!(rr::input_monitored(InputMonitor::WhenArmed, true, false, false));
        assert!(!rr::input_monitored(InputMonitor::WhenArmed, false, true, true));
        assert!(rr::input_monitored(InputMonitor::Automatic, true, false, false)); // stopped: hears
        assert!(!rr::input_monitored(InputMonitor::Automatic, true, true, false)); // playing, not recording: silent
        assert!(rr::input_monitored(InputMonitor::Automatic, true, true, true));
        assert!(rr::input_monitored(InputMonitor::On, false, true, false));

        let mut track = MixerTrack::default();
        track.input_channel = 0;
        assert_eq!(rr::input_channels_of(&track, 3), (0, 2));
        track.input_stereo = false;
        assert_eq!(rr::input_channels_of(&track, 3), (0, 1));
        track.input_stereo = true;
        assert_eq!(rr::input_channels_of(&track, 1), (0, 1)); // no second channel on the device
        track.input_channel = 3;
        assert_eq!(rr::input_channels_of(&track, 3), (0, 0)); // past the device: none
        track.input_channel = -1;
        assert_eq!(rr::input_channels_of(&track, 3), (0, 0));
    }
}

// ---------------------------------------------------------------- RenderAhead (tests/RenderAhead190gqTests.inc, pure-logic part)

#[test]
fn render_ahead_plans_blocks_as_the_callback_does() {
    use crate::render_ahead::renderahead::{plan_sub_block, transport_tps, TransportModel};
    use lynx_core::song::markerplan::{JumpKind, MarkerJump, MarkerPlan};

    let mut m = TransportModel::new();
    m.sample_rate = 44100.0;
    m.device_block = 64;
    m.song_mode = true;
    m.loop_start = 960.0;
    m.loop_end = 1920.0;
    let tps = transport_tps(120.0, 44100.0);

    // inside the loop: one sub-block of the whole device block
    let a = plan_sub_block(&m, 1000.0, 0, tps);
    assert!(a.start == 1000.0 && a.samples == 64 && a.next == 1000.0 + 64.0 * tps && !a.last);

    // the loop's end inside the block: split there, the position back to the loop's start
    let before = 1920.0 - 10.5 * tps;
    let b = plan_sub_block(&m, before, 0, tps);
    assert_eq!(b.samples, 11);
    assert_eq!(b.next, 960.0);
    let c = plan_sub_block(&m, b.next, b.samples, tps);
    assert!(c.start == 960.0 && c.samples == 53);

    // already past the end (a seek there): wrapped first
    let d = plan_sub_block(&m, 1925.0, 0, tps);
    assert!(d.start == 960.0 && d.samples == 64);

    // no loop region: the song's end
    m.loop_start = 0.0;
    m.loop_end = 0.0;
    m.song_end = 3840.0;
    let e = plan_sub_block(&m, 3840.0 - 5.2 * tps, 0, tps);
    assert!(e.samples == 6 && e.next == 0.0);

    // Pattern mode: the position runs on
    m.song_mode = false;
    let f = plan_sub_block(&m, 5000.0, 0, tps);
    assert!(f.samples == 64 && f.next == 5000.0 + 64.0 * tps);

    // a marker jump inside the block: nothing after it is foreseen
    m.song_mode = true;
    let mut plan = MarkerPlan::default();
    plan.count = 1;
    plan.jumps[0] = MarkerJump { at: 3000, kind: JumpKind::Jump, to: 100 };
    m.markers = Some(plan);
    m.song_end = 0.0;
    let g = plan_sub_block(&m, 3000.0 - 20.2 * tps, 0, tps);
    assert!(g.samples == 21 && g.last);

    // the user's quantized jump waiting: the same
    if let Some(ref mut p) = m.markers {
        p.count = 0;
    }
    m.pending_at = 2000.0;
    let h = plan_sub_block(&m, 2000.0 - 3.5 * tps, 0, tps);
    assert!(h.samples == 4 && h.last);
}

// RenderAhead.cpp `prepare` / `producing` / the tweak hold (tests/RenderAhead190gqTests.inc's rig: prepare at
// 44100/2048, the window defaulting to about 23 ms when the caller never set one)
#[test]
fn render_ahead_prepare_producing_and_tweak_hold() {
    use crate::render_ahead::renderahead::{transport_tps, Partition, SubBlock};
    use crate::render_ahead::RenderAhead;
    use crate::rack_render::SplitBlock;

    let mut a = RenderAhead::default();
    a.set_window_samples(0);
    a.prepare(44100.0, 32);
    assert_eq!(a.window_samples(), 1023); // lround(0.0232 * 44100)
    assert_eq!(a.max_block(), 64); // prepare's floor
    assert_eq!(a.sample_rate(), 44100.0);
    assert!(!a.halted() && !a.is_running() && !a.engaged());

    assert!(a.engage(Partition::default(), 64, 512));
    assert_eq!(a.entry_count(), 64); // min(maxEntries, poolSamples / stride)
    assert_eq!(a.target_fill(), 16); // ceil(1023 / 64)
    assert!(a.model_stop()); // engage: nothing past the last planned block is foreseen
    a.set_running(true);
    assert!(!a.producing()); // modelStop alone blocks the thread
    let sb = SubBlock { start: 0.0, samples: 64, next: 64.0 * transport_tps(120.0, 44100.0), last: false };
    a.advance_thread_model(&sb, 64);
    assert!(!a.model_stop());
    assert_eq!(a.next_done(), 0); // a whole device block wraps to 0
    assert!(a.producing()); // fill 0 < target 16

    for i in 0..16 {
        assert!(a.produce(i as f64 * 64.0, 64, true, &mut |l, _| {
            l.fill(1.0);
            SplitBlock::new(64)
        }));
    }
    assert_eq!(a.ring_fill(), 16);
    assert!(!a.producing()); // the window is full

    // the tweak hold: 250 ms at 44.1 kHz = 11025 samples, the target drops to one block
    a.tweak_tick(7, 64);
    assert_eq!(a.tweak_hold_samples(), 11025); // a changed count re-arms; that block does not count down
    assert_eq!(a.effective_target_fill(), 1);
    a.tweak_tick(7, 1025);
    assert_eq!(a.tweak_hold_samples(), 10000);
    a.tweak_tick(8, 10000);
    assert_eq!(a.tweak_hold_samples(), 11025); // a new tweak re-arms again
    a.tweak_tick(8, 20000);
    assert_eq!(a.tweak_hold_samples(), 0);
    assert_eq!(a.effective_target_fill(), 16);

    a.set_drain(true);
    assert!(!a.producing());
    a.set_drain(false);
    a.halt();
    assert!(a.halted() && !a.producing() && !a.engaged());
    a.resume();
    assert!(!a.halted());

    // prepare while engaged drops the ring and resets it; a set window survives, an unset one recomputes
    assert!(a.engage(Partition::default(), 64, 512));
    assert!(a.produce(0.0, 64, true, &mut |_, _| SplitBlock::new(64)));
    assert_eq!(a.ring_fill(), 1);
    a.prepare(48000.0, 512);
    assert!(!a.engaged());
    assert_eq!(a.ring_fill(), 0);
    assert_eq!(a.entry_count(), 0);
    assert_eq!(a.window_samples(), 1023);
    assert_eq!(a.sample_rate(), 48000.0);
    a.set_window_samples(0);
    a.prepare(48000.0, 512);
    assert_eq!(a.window_samples(), 1114); // lround(0.0232 * 48000)
}

// RenderAhead.cpp threadLoop job choice + the inline sync point (processBlock's `planSubBlock` there)
#[test]
fn render_ahead_thread_model_worker_choice_and_pacing() {
    use crate::render_ahead::renderahead::{plan_sub_block, transport_tps, Partition, TransportModel};
    use crate::render_ahead::RenderAhead;

    let mut a = RenderAhead::default();
    a.prepare(44100.0, 512);
    assert!(a.engage(Partition::default(), 64, 512)); // target fill 16 at the default window
    let mut m = TransportModel::new();
    m.device_block = 64;
    m.song_mode = true;
    m.loop_start = 960.0;
    m.loop_end = 1920.0;
    a.adopt_thread_model(m.clone());
    assert!(a.model_stop());
    a.set_running(true);
    let tps = transport_tps(120.0, 44100.0);
    assert!(a.plan_thread_job(tps).is_none()); // modelStop: nothing is foreseen yet

    // the callback renders one block inline and the thread goes on after it, exactly as planned
    let inline = plan_sub_block(&m, 1000.0, 0, tps);
    assert!(a.sync_model_after_inline(&inline, 1000.0, 64, 0, 64));
    assert!(!a.model_stop());
    assert_eq!(a.next_done(), 0);
    assert!((a.next_position() - (1000.0 + 64.0 * tps)).abs() < 1e-9);
    let tj = a.plan_thread_job(tps).expect("producing after the inline sync");
    assert_eq!(tj.start, 1000.0 + 64.0 * tps);
    assert_eq!(tj.samples, 64);
    a.advance_thread_model(&tj, 64);
    // a block the model did not plan stops the thread again
    assert!(!a.sync_model_after_inline(&inline, 1000.0, 32, 0, 64));
    assert!(a.model_stop());

    // the worker choice: thin window -> workers; comfortable -> serial; starving -> workers only near dry
    let d = a.thread_job_decision(0, true, false, false);
    assert!(d.use_workers && !d.park_after);
    assert!(!a.thread_job_decision(10, true, false, false).use_workers);
    assert!(!a.thread_job_decision(0, false, false, false).use_workers); // no pool
    assert!(a.thread_job_decision(1, true, true, false).use_workers);
    assert!(!a.thread_job_decision(2, true, true, false).use_workers);
    assert!(a.thread_job_decision(0, true, false, true).park_after); // last block: park the workers

    // a serial load of 0.8 (job time / block time, EMA 0.1): heavy, the workers take part for good...
    let job_ns = 0.8 * 512.0 / 44100.0 * 1.0e9;
    for _ in 0..64 {
        a.note_thread_job(false, job_ns, 512, 44100.0);
    }
    assert!(a.serial_load() >= 0.7);
    assert_eq!(a.jobs_since_serial(), 0);
    assert!((a.serial_load_seen() - a.serial_load() as f32).abs() < 1e-6);
    assert!(a.thread_job_decision(10, true, false, false).use_workers);
    // ...except one serial measure every 256 worker jobs while the window is at least half full
    for _ in 0..256 {
        a.note_thread_job(true, 0.0, 512, 44100.0);
    }
    assert_eq!(a.jobs_since_serial(), 256);
    assert!(!a.thread_job_decision(10, true, false, false).use_workers);
    assert!(!a.thread_job_decision(10, true, true, false).use_workers); // starving ignores heavy

    // pacing while the UI starves: as long as the block took, clamped to 0.5..4 ms
    assert_eq!(a.pace_ms(2.0e6, true, 1, false), Some(2.0));
    assert_eq!(a.pace_ms(100.0e6, true, 5, false), Some(4.0));
    assert_eq!(a.pace_ms(1000.0, true, 1, false), Some(0.5));
    assert_eq!(a.pace_ms(2.0e6, false, 1, false), None);
    assert_eq!(a.pace_ms(2.0e6, true, 1, true), None);
    assert_eq!(a.pace_ms(2.0e6, true, 0, false), None);
}

// RenderAhead.cpp processBlock decisions: `want` / `hardStop` / steady block size / editor poll / engage-blocked,
// and routeLiveEvents' promotion (the live note into the part rendered ahead joins the live part)
#[test]
fn render_ahead_want_steady_blocked_and_live_routing() {
    use crate::render_ahead::renderahead::{Block, Partition, TransportModel};
    use crate::render_ahead::{LiveRoute, RenderAhead};
    use std::sync::atomic::Ordering;

    let mut a = RenderAhead::default();
    a.prepare(44100.0, 512);
    let mut m = TransportModel::new();
    m.device_block = 64;
    let mut block = Block::new();
    block.playing = true;
    block.samples = 64;
    assert!(a.want(true, Some(&m), &block, false));
    assert!(!a.want(false, Some(&m), &block, false)); // the option is off
    assert!(!a.want(true, None, &block, false));
    let mut bad = m.clone();
    bad.predictable = false;
    assert!(!a.want(true, Some(&bad), &block, false));
    let mut b2 = block;
    b2.metering = false;
    assert!(!a.want(true, Some(&m), &b2, false));
    let mut b2 = block;
    b2.tempo_override = 120.0;
    assert!(!a.want(true, Some(&m), &b2, false));
    let mut b2 = block;
    b2.samples = 0;
    assert!(!a.want(true, Some(&m), &b2, false));
    let mut big = m.clone();
    big.device_block = 1024; // over prepare's max block
    assert!(!a.want(true, Some(&big), &block, false));
    assert!(!a.want(true, Some(&m), &block, true)); // no audio pool yet

    assert!(a.engage(Partition::default(), 64, 512));
    assert!(!a.hard_stop(Some(&m), &block, false));
    let mut stopped = block;
    stopped.playing = false;
    assert!(a.hard_stop(Some(&m), &stopped, false));
    assert!(a.hard_stop(Some(&m), &b2, false)); // b2 has 0 samples here
    let mut b2 = block;
    b2.tempo_override = 120.0;
    assert!(a.hard_stop(Some(&m), &b2, false));
    let mut other = m.clone();
    other.device_block = 128; // not the engaged stride
    assert!(a.hard_stop(Some(&other), &block, false));
    assert!(a.hard_stop(Some(&m), &block, true));

    // steady: with an engagement made, the block size must hold for half a second
    assert!(!a.steady());
    a.note_block_size(64, 22050);
    assert_eq!(a.stable_samples(), 0); // first sighting resets
    assert!(!a.steady());
    a.note_block_size(64, 22050);
    assert_eq!(a.stable_samples(), 22050);
    assert!(a.steady());
    a.note_block_size(128, 22050);
    assert_eq!(a.stable_samples(), 0);
    assert!(!a.steady());

    // the editors are polled every 2048 samples
    assert!(!a.editor_poll_tick(1024));
    assert!(a.editor_poll_tick(1024));
    assert!(a.editor_poll_tick(2048));

    // a failed engage blocks re-trying for the same serial, targets and live seed
    assert!(!a.engage_blocked_for(7, 3, 0));
    a.record_engage_attempt(false, 7, 3, 0);
    assert!(a.engage_blocked_for(7, 3, 0));
    assert!(!a.engage_blocked_for(8, 3, 0));
    assert!(!a.engage_blocked_for(7, 4, 0));
    assert!(!a.engage_blocked_for(7, 3, 1));
    a.record_engage_attempt(true, 7, 3, 0);
    assert!(!a.engage_blocked_for(7, 3, 0));
    assert!(a.sticky_on());
    a.on_not_playing();
    assert!(!a.sticky_on());

    // live-note routing on a partition with channels 0 and 2 ahead
    let mut a = RenderAhead::default();
    a.prepare(44100.0, 512);
    let mut p = Partition::default();
    p.ahead_channel = vec![1, 0, 1];
    assert!(a.engage(p, 64, 512));
    assert_eq!(a.route_live_event(0), LiveRoute::ForwardNewPromotion);
    assert_eq!(a.promoted_count(), 1);
    assert!(a.promotion_pending());
    assert_eq!(a.stats.promoted.load(Ordering::Relaxed), 1);
    assert_eq!(a.route_live_event(0), LiveRoute::ForwardKnown);
    assert_eq!(a.stats.promoted.load(Ordering::Relaxed), 1);
    assert_eq!(a.route_live_event(1), LiveRoute::Local);
    assert_eq!(a.route_live_event(5), LiveRoute::Local);
    assert_eq!(a.route_live_event(-1), LiveRoute::Both);
    assert_eq!(a.route_live_event(2000), LiveRoute::Local); // past maxChannels
    assert!(a.partition_changed_tick(3));
    assert!(!a.promotion_pending());
    assert!(!a.partition_changed_tick(3));
    assert!(a.partition_changed_tick(4));
    a.on_not_playing();
    assert_eq!(a.promoted_count(), 0);
    assert_eq!(a.route_live_event(2), LiveRoute::ForwardNewPromotion);

    // the jobs' transport options: any change waits for a sync
    let mut a = RenderAhead::default();
    let m = TransportModel::new();
    a.adopt_thread_model(m.clone());
    let jb = Block::new();
    a.set_job_options(&jb, false, false, -1.0);
    assert!(!a.job_options_changed(false, false, -1.0, &jb, &m));
    assert!(a.job_options_changed(true, false, -1.0, &jb, &m)); // recording flipped
    let mut jb2 = jb;
    jb2.play_truncated = false;
    assert!(a.job_options_changed(false, false, -1.0, &jb2, &m));
    let mut m2 = m.clone();
    m2.song_end = 3840.0;
    assert!(a.job_options_changed(false, false, -1.0, &jb, &m2));

    // the renderer claim: the thread's one attempt, then the callback's spin
    assert!(a.try_claim_for_thread());
    assert!(!a.try_claim_for_thread());
    assert_eq!(a.owner(), 1);
    a.release_claim();
    assert!(a.claim_for_callback());
    assert_eq!(a.owner(), 2);
    a.release_claim();
    assert_eq!(a.owner(), 0);
}

// ---------------------------------------------------------------- SnapshotExchange (tests.cpp, Issue32Tests.inc, Bugs190cTests.inc)

mod snapshot_exchange_tests {
    use crate::snapshot_exchange::SnapshotExchange;
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::{Arc, Mutex};

    struct Counted {
        value: i32,
        alive: Arc<AtomicI32>,
    }

    impl Counted {
        fn new(value: i32, alive: &Arc<AtomicI32>) -> Box<Self> {
            alive.fetch_add(1, Ordering::Relaxed);
            Box::new(Self { value, alive: Arc::clone(alive) })
        }
    }

    impl Drop for Counted {
        fn drop(&mut self) {
            self.alive.fetch_sub(1, Ordering::Relaxed);
        }
    }

    // tests.cpp: TEST (snapshot_exchange_hands_over_and_recycles)
    #[test]
    fn hands_over_and_recycles() {
        let alive = Arc::new(AtomicI32::new(0));
        {
            let x: SnapshotExchange<Counted> = SnapshotExchange::new();
            assert!(x.acquire().is_none());

            x.publish(Counted::new(1, &alive));
            assert_eq!(x.acquire().unwrap().value, 1);

            x.publish(Counted::new(2, &alive));
            x.publish(Counted::new(3, &alive)); // 2 was never read: freed immediately
            assert_eq!(alive.load(Ordering::Relaxed), 2);
            assert_eq!(x.acquire().unwrap().value, 3);
            assert_eq!(alive.load(Ordering::Relaxed), 2); // 1 was returned, but only the UI frees it
            x.collect_garbage();
            assert_eq!(alive.load(Ordering::Relaxed), 1);

            // without collection, the return slots fill up and the audio side holds on to the current one
            for i in 0..20 {
                x.publish(Counted::new(10 + i, &alive));
                assert!(x.acquire().is_some());
            }
        }
        assert_eq!(alive.load(Ordering::Relaxed), 0);
    }

    // Issue32Tests.inc: issue36_retired_racks_go_to_the_owner_not_freed_in_the_collecting_callback
    #[test]
    fn retired_racks_go_to_the_owner_not_freed_in_the_collecting_callback() {
        // the racks the audio thread returns are handed to `dispose` (the engine frees them from
        // a message of their own) instead of being deleted inside collect_garbage()
        let alive = Arc::new(AtomicI32::new(0));
        let handed: Arc<Mutex<Vec<Box<Counted>>>> = Arc::new(Mutex::new(Vec::new()));
        {
            let mut x: SnapshotExchange<Counted> = SnapshotExchange::new();
            let sink = Arc::clone(&handed);
            x.set_dispose(move |p| sink.lock().unwrap().push(p));
            x.publish(Counted::new(0, &alive));
            x.acquire();
            x.publish(Counted::new(0, &alive));
            x.acquire(); // the first one is returned
            x.collect_garbage();
            assert_eq!(handed.lock().unwrap().len(), 1);
            assert_eq!(alive.load(Ordering::Relaxed), 2); // not freed by collect_garbage
            handed.lock().unwrap().clear();
            assert_eq!(alive.load(Ordering::Relaxed), 1);
        }
        assert_eq!(alive.load(Ordering::Relaxed), 0); // the exchange still frees what it holds itself
    }

    // Bugs190cTests.inc: issue134_an_unread_snapshot_goes_to_the_owner_like_a_returned_one
    #[test]
    fn an_unread_snapshot_goes_to_the_owner_like_a_returned_one() {
        // With no audio callback running nothing takes the published rack, so the next publish
        // replaces it: it is handed to `dispose` instead of being deleted there and then.
        let alive = Arc::new(AtomicI32::new(0));
        let handed: Arc<Mutex<Vec<Box<Counted>>>> = Arc::new(Mutex::new(Vec::new()));
        {
            let mut x: SnapshotExchange<Counted> = SnapshotExchange::new();
            let sink = Arc::clone(&handed);
            x.set_dispose(move |p| sink.lock().unwrap().push(p));
            x.publish(Counted::new(0, &alive));
            x.publish(Counted::new(0, &alive)); // the first was never read
            assert_eq!(handed.lock().unwrap().len(), 1);
            assert_eq!(alive.load(Ordering::Relaxed), 2); // handed over, not freed inside publish
            x.publish(Counted::new(0, &alive));
            assert_eq!(handed.lock().unwrap().len(), 2);
            assert_eq!(alive.load(Ordering::Relaxed), 3);
            let active = x.acquire();
            assert!(active.is_some() && handed.lock().unwrap().len() == 2); // the newest one is what the audio thread gets
            handed.lock().unwrap().clear();
            assert_eq!(alive.load(Ordering::Relaxed), 1);
        }
        assert_eq!(alive.load(Ordering::Relaxed), 0);

        // without an owner it is freed at once, as before
        {
            let x: SnapshotExchange<Counted> = SnapshotExchange::new();
            x.publish(Counted::new(0, &alive));
            x.publish(Counted::new(0, &alive));
            assert_eq!(alive.load(Ordering::Relaxed), 1);
        }
        assert_eq!(alive.load(Ordering::Relaxed), 0);
    }

    // The render-ahead path (no C++ unit test: `RenderAhead::acquireHolding` / `retire`).
    #[test]
    fn holding_and_retiring_a_previous_snapshot() {
        let alive = Arc::new(AtomicI32::new(0));
        {
            let x: SnapshotExchange<Counted> = SnapshotExchange::new();
            let (active, previous) = x.acquire_holding();
            assert!(active.is_none() && previous.is_none());

            x.publish(Counted::new(1, &alive));
            let (active, previous) = x.acquire_holding();
            assert_eq!(active.unwrap().value, 1);
            assert!(previous.is_none()); // nothing was active before

            x.publish(Counted::new(2, &alive));
            let (active, previous) = x.acquire_holding();
            assert_eq!(active.unwrap().value, 2);
            let previous = previous.expect("the first one is held");
            assert_eq!(previous.value, 1);
            assert_eq!(alive.load(Ordering::Relaxed), 2); // held, not freed
            assert!(x.retire(previous).is_ok());
            x.collect_garbage();
            assert_eq!(alive.load(Ordering::Relaxed), 1);

            // no new snapshot: nothing is taken, the current one stays
            let (active, previous) = x.acquire_holding();
            assert_eq!(active.unwrap().value, 2);
            assert!(previous.is_none());
            assert!(!x.has_incoming());
        }
        assert_eq!(alive.load(Ordering::Relaxed), 0);
    }
}

// ---------------------------------------------------------------- RtStats (tests.cpp, tests/FixedBlockTests118.inc, tests/Stability190ggTests.inc)

mod rt_stats_tests {
    use crate::rt_stats::RtStats;

    // core/Dropouts.h's packing, for the slowest call a block over its deadline names.
    const EFFECT_BASE: u32 = 0x10_0000;
    fn pack(ns: u64, unit: u32) -> u64 {
        (ns.min((1u64 << 40) - 1) << 24) | u64::from(unit & 0xFF_FFFF)
    }
    fn channel_unit(channel: u32) -> u32 {
        channel + 1
    }
    fn effect_unit(key: u32) -> u32 {
        EFFECT_BASE + key
    }
    fn unit_of(packed: u64) -> u32 {
        (packed & 0xFF_FFFF) as u32
    }

    // tests.cpp: TEST (realtime_stats_count_deadline_misses_and_late_calls)
    #[test]
    fn counts_deadline_misses_and_late_calls() {
        let stats = RtStats::new();
        // 10 ms deadline: 3 ms, 9 ms (80-100 %), 12 ms (over), then a call 40 ms after the previous one (late)
        stats.record(100.0, 3.0, 10.0, 0);
        stats.record(110.0, 9.0, 10.0, 0);
        stats.record(120.0, 12.0, 10.0, 0);
        stats.record(160.0, 2.0, 10.0, 0);
        let s = stats.snapshot();
        assert_eq!(s.callbacks, 4);
        assert_eq!(s.over_budget, 1);
        assert_eq!(s.near_budget, 1);
        assert_eq!(s.late_calls, 1);
        assert!((s.max_load - 1.2).abs() < 1e-9);
        assert!((s.average_load - 26.0 / 40.0).abs() < 1e-3);
        assert!(s.histogram[3] == 1 && s.histogram[9] == 1 && s.histogram[12] == 1 && s.histogram[2] == 1);
        assert!((stats.take_window_max_load() - 1.2).abs() < 1e-9 && stats.take_window_max_load() == 0.0);
        // a device restart is not a late call
        stats.device_restarted();
        stats.record(5000.0, 1.0, 10.0, 0);
        assert_eq!(stats.snapshot().late_calls, 1);
        stats.reset();
        let s = stats.snapshot();
        assert!(s.callbacks == 0 && s.max_load == 0.0);
    }

    // tests/FixedBlockTests118.inc: TEST (underrun_count_prefers_the_driver)
    #[test]
    fn underrun_count_prefers_the_driver() {
        assert_eq!(RtStats::underrun_count(3, 2, -1), 5); // no driver count: LYNX's own estimate
        assert_eq!(RtStats::underrun_count(3, 2, 0), 0); // the driver says none
        assert_eq!(RtStats::underrun_count(0, 0, 7), 7);
    }

    // tests/Stability190ggTests.inc: TEST (stability190gg_rtstats_keeps_the_slowest_of_the_late_block)
    #[test]
    fn keeps_the_slowest_of_the_late_block() {
        let stats = RtStats::new();
        stats.record(10.0, 2.0, 10.0, pack(900_000, channel_unit(1))); // 20 %: fine
        assert_eq!(stats.snapshot().last_over_slowest, 0);
        stats.record(20.0, 12.5, 10.0, pack(9_000_000, effect_unit(12))); // 125 %: over
        stats.record(30.0, 3.0, 10.0, pack(100, channel_unit(4))); // fine again
        let s = stats.snapshot();
        assert_eq!(s.over_budget, 1);
        assert_eq!(unit_of(s.last_over_slowest), effect_unit(12));
        assert!((s.last_over_load - 1.25).abs() < 0.002);
        // the dropout log's window is its own: the CPU meter taking its window leaves it alone
        assert!((stats.take_window_max_load() - 1.25).abs() < 0.002);
        assert!((stats.take_dropout_window_max_load() - 1.25).abs() < 0.002);
        assert_eq!(stats.take_dropout_window_max_load(), 0.0);
        stats.reset();
        let s = stats.snapshot();
        assert!(s.last_over_slowest == 0 && s.last_over_load == 0.0);
    }
}

// ---------------------------------------------------------------- RackRenderer.cpp batched-block plans (buildUnitParams / buildLivePlan)

mod rack_batch_plan_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{
        Automation, AutomationLiveSource, ChannelDef, InstrumentKind, MixerTrack, Song,
    };

    fn channels(n: usize) -> Vec<ChannelDef> {
        vec![ChannelDef::default(); n]
    }

    fn live_automation(channel: i32) -> Automation {
        Automation { source: AutomationLiveSource { channel, ..Default::default() }, ..Default::default() }
    }

    fn binding(automation: i32, channel: i32, track: i32, slot: i32, param: i32) -> rr::PluginParamBinding {
        rr::PluginParamBinding { automation, channel, track, slot, param }
    }

    // RackRenderer.cpp buildUnitParams: each binding's unit as applyPluginParam reaches it, in binding order.
    #[test]
    fn unit_params_groups_bindings_by_unit_in_order() {
        let kinds = [InstrumentKind::Plugin, InstrumentKind::Plugin];
        let present = [true, true];
        let effects = vec![Vec::new(), vec![rr::EffectUnit::default()]];
        let params = [binding(0, 1, 0, 0, 10), binding(1, -1, 1, 0, 20), binding(2, 0, 0, 0, 30), binding(3, 1, 0, 0, 40)];
        let state = rr::UnitParamsState {
            channel_kinds: &kinds,
            instruments_present: &present,
            mixer_tracks: 2,
            effects: &effects,
            plugin_params: &params,
            ..Default::default()
        };
        let plan = rr::build_unit_params(&state);
        assert!(plan.ok);
        let t1 = rr::MAX_RENDER_CHANNELS + 1;
        assert_eq!(&plan.start[0..3], &[0, 1, 3]);
        assert_eq!(&plan.start[t1..t1 + 2], &[3, 4]);
        assert_eq!(plan.params, vec![2, 0, 3, 1]);
    }

    // RackRenderer.cpp buildUnitParams: -2 (another unit) refuses the whole batch; -1 (sets nothing) is skipped.
    #[test]
    fn unit_params_refuses_cross_unit_bindings() {
        let kinds = [InstrumentKind::MidiOut, InstrumentKind::Plugin];
        let present = [true, true];
        let midi = [true, false];
        let params = [binding(0, 0, 0, 0, lynx_core::midicontrols::CC_BASE)];
        let state = rr::UnitParamsState {
            channel_kinds: &kinds,
            instruments_present: &present,
            midi_targets_nonempty: &midi,
            plugin_params: &params,
            ..Default::default()
        };
        assert!(!rr::build_unit_params(&state).ok);

        // a pitch bend on a Layer reaches its children
        let kinds = [InstrumentKind::Layer];
        let params = [binding(0, 0, 0, 0, lynx_core::midicontrols::PITCH_BEND_BASE)];
        let state = rr::UnitParamsState { channel_kinds: &kinds, instruments_present: &present[..1], plugin_params: &params, ..Default::default() };
        let plan = rr::build_unit_params(&state);
        assert!(!plan.ok && !plan.bend);

        // a track binding past the effects sets nothing (-1) when it names a slot
        let effects = vec![Vec::new()];
        let params = [binding(0, -1, 0, 3, 0)];
        let state = rr::UnitParamsState { effects: &effects, plugin_params: &params, ..Default::default() };
        let plan = rr::build_unit_params(&state);
        assert!(plan.ok && plan.params.is_empty());

        // a negative slot reaches another unit (-2)
        let params = [binding(0, -1, 0, -1, 0)];
        let state = rr::UnitParamsState { effects: &effects, plugin_params: &params, ..Default::default() };
        assert!(!rr::build_unit_params(&state).ok);
    }

    // RackRenderer.cpp buildUnitParams: the bend and timed flags, and follow-held-notes slots.
    #[test]
    fn unit_params_marks_bend_timed_and_held() {
        let kinds = [InstrumentKind::Synth];
        let present = [true];
        let timed = [true];
        let params = [binding(0, 0, 0, 0, 10)];
        let state = rr::UnitParamsState {
            channel_kinds: &kinds,
            instruments_present: &present,
            instrument_takes_timed: &timed,
            plugin_params: &params,
            ..Default::default()
        };
        let plan = rr::build_unit_params(&state);
        assert!(plan.ok && plan.timed && !plan.bend);
        // a pitch bend returns before the timed check (applyLiveControl handles it)
        let params = [binding(0, 0, 0, 0, lynx_core::midicontrols::PITCH_BEND_BASE)];
        let state = rr::UnitParamsState { plugin_params: &params, channel_kinds: &kinds, instruments_present: &present, ..Default::default() };
        let plan = rr::build_unit_params(&state);
        assert!(plan.ok && plan.bend && !plan.timed);

        // an automated held-note follower is refused; a plain one with static settings is not
        let effects = vec![vec![
            rr::EffectUnit { follows_held_notes: true, ..Default::default() },
            rr::EffectUnit { follows_held_notes: true, follows_held_notes_with_params: true, ..Default::default() },
        ]];
        let auto = vec![vec![[0; lynx_core::song::mixer::MAX_EFFECT_PARAMS], [-1; lynx_core::song::mixer::MAX_EFFECT_PARAMS]]];
        let state = rr::UnitParamsState { effects: &effects, effect_param_auto: &auto, ..Default::default() };
        assert!(rr::build_unit_params(&state).held);
        let plain = vec![vec![effects[0][0]]];
        let state = rr::UnitParamsState { effects: &plain, ..Default::default() };
        assert!(!rr::build_unit_params(&state).held);
        let effects = vec![vec![rr::EffectUnit { follows_held_notes: true, follows_held_notes_with_params: true, ..Default::default() }]];
        let state = rr::UnitParamsState { effects: &effects, ..Default::default() };
        assert!(rr::build_unit_params(&state).held);
    }

    fn plan_song() -> Song {
        let mut song = Song::default();
        song.channels.assign(channels(3));
        song.mixer.assign(vec![MixerTrack::default(); 2]);
        song.automations.push(live_automation(1));
        song
    }

    // RackRenderer.cpp buildLivePlan: the source's upstream closure is round A, the rest round B.
    #[test]
    fn live_plan_splits_the_rounds() {
        let song = plan_song();
        let present = [true, true, true];
        let next_start = [0, 1, 2, 2, 2];
        let next = [1, 3];
        let fused = [-1, -1, -1, -1];
        let indegree = [0, 1, 0, 2];
        let live = [0];
        let state = rr::LivePlanState {
            instruments_present: &present,
            live_automations: &live,
            graph_next_start: &next_start,
            graph_next: &next,
            graph_fused: &fused,
            graph_indegree: &indegree,
            ..Default::default()
        };
        let plan = rr::build_live_plan(&song, &state);
        assert!(plan.ok && plan.why.is_empty());
        assert_eq!(plan.in_a, vec![true, true, false, false]);
        assert_eq!(plan.roots_a, vec![0]);
        assert_eq!(plan.roots_b, vec![2]);
        assert_eq!((plan.count_a, plan.count_b), (2, 2));
        assert_eq!(plan.source_start, vec![0, 0, 1, 1, 1]);
        assert_eq!(plan.sources, vec![0]);
    }

    // RackRenderer.cpp buildLivePlan: a round-A unit that reads a live value from a source it cannot have seen.
    #[test]
    fn live_plan_refuses_a_late_read() {
        let song = plan_song();
        let present = [true, true, true];
        let next_start = [0, 1, 2, 2, 2];
        let next = [1, 3];
        let fused = [-1, -1, -1, -1];
        let indegree = [0, 1, 0, 2];
        let live = [0];
        let volume = [0, -1, -1]; // channel 0 reads automation 0, whose source is channel 1
        let state = rr::LivePlanState {
            instruments_present: &present,
            live_automations: &live,
            graph_next_start: &next_start,
            graph_next: &next,
            graph_fused: &fused,
            graph_indegree: &indegree,
            channel_volume_auto: &volume,
            ..Default::default()
        };
        let plan = rr::build_live_plan(&song, &state);
        assert!(!plan.ok);
        assert_eq!(plan.why, "a round-A channel reads a live value its source may not have written yet");
    }

    // RackRenderer.cpp buildLivePlan: every other reader or writer of a live slot refuses the two rounds.
    #[test]
    fn live_plan_refuses_other_readers_and_writers() {
        use rr::ModRoutePlay;
        let song = plan_song();
        let present = [true, true, true];
        let next_start = [0, 0, 0, 0, 0];
        let fused = [-1, -1, -1, -1];
        let indegree = [0, 0, 0, 0];
        let live = [0];
        let base = rr::LivePlanState {
            instruments_present: &present,
            live_automations: &live,
            graph_next_start: &next_start,
            graph_fused: &fused,
            graph_indegree: &indegree,
            ..Default::default()
        };
        // a zone clip on the live automation
        let zone = [1u8];
        let state = rr::LivePlanState { zone_automations: &zone, ..base };
        assert_eq!(rr::build_live_plan(&song, &state).why, "clips, zone, tempo or crossfader on a live automation");
        // the tempo and the crossfader
        let state = rr::LivePlanState { tempo_automation: 0, ..base };
        assert!(!rr::build_live_plan(&song, &state).ok);
        let state = rr::LivePlanState { crossfader_automation: 0, ..base };
        assert!(!rr::build_live_plan(&song, &state).ok);
        // a VCA level
        let vca = [0];
        let state = rr::LivePlanState { vca_level_auto: &vca, ..base };
        assert_eq!(rr::build_live_plan(&song, &state).why, "a live VCA level");
        // a lane, its peer, a link, a modulator route, a pattern event lane
        let lane = [rr::LanePlay { automation: 0, ..Default::default() }];
        let state = rr::LivePlanState { lane_automations: &lane, ..base };
        assert_eq!(rr::build_live_plan(&song, &state).why, "a live automation's lane");
        let lane = [rr::LanePlay { automation: -1, clip_peers: vec![0], ..Default::default() }];
        let state = rr::LivePlanState { lane_automations: &lane, ..base };
        assert_eq!(rr::build_live_plan(&song, &state).why, "a live lane peer");
        let link = [rr::LinkSlot { automation: -1, slot: 0, formula: Default::default(), scale: Vec::new(), members: Vec::new() }];
        let state = rr::LivePlanState { link_slots: &link, ..base };
        assert_eq!(rr::build_live_plan(&song, &state).why, "a link on a live slot");
        let routes = [ModRoutePlay { slot: 0, source: -1 }];
        let state = rr::LivePlanState { mod_routes: &routes, ..base };
        assert_eq!(rr::build_live_plan(&song, &state).why, "a modulator on a live slot");
        let events = [rr::EventLane { slot: 0, ..Default::default() }];
        let state = rr::LivePlanState { event_lanes: &events, ..base };
        assert_eq!(rr::build_live_plan(&song, &state).why, "pattern events on a live slot");
    }

    // RackRenderer.cpp buildLivePlan: the live index must exist; a source must be a task; no round A refuses.
    #[test]
    fn live_plan_refuses_bad_indices_and_sources() {
        let mut song = Song::default();
        song.channels.assign(channels(2));
        song.mixer.assign(vec![MixerTrack::default()]);
        let present = [true, true];
        let next_start = [0, 0, 0];
        let fused = [-1, -1];
        let indegree = [0, 0];
        let live = [0];
        // no automation 0 in the song
        let state = rr::LivePlanState {
            instruments_present: &present,
            live_automations: &live,
            graph_next_start: &next_start,
            graph_fused: &fused,
            graph_indegree: &indegree,
            ..Default::default()
        };
        assert_eq!(rr::build_live_plan(&song, &state).why, "automation index");
        // the Master is not a task
        song.automations.push(Automation { source: AutomationLiveSource { track: 0, ..Default::default() }, ..Default::default() });
        let plan = rr::build_live_plan(&song, &state);
        assert!(!plan.ok);
        assert_eq!(plan.why, "a source that is not a task (the Master, an empty slot, a channel past the graph)");
        // a channel past the graph
        song.automations[0] = live_automation(2);
        assert_eq!(rr::build_live_plan(&song, &state).why, "a source that is not a task (the Master, an empty slot, a channel past the graph)");
        // all of round A fused into itself: no round A
        song.automations[0] = live_automation(0);
        song.automations.push(live_automation(1));
        let live = [0, 1];
        let fused = [1, 0];
        let state = rr::LivePlanState {
            instruments_present: &present,
            live_automations: &live,
            graph_next_start: &next_start,
            graph_fused: &fused,
            graph_indegree: &indegree,
            ..Default::default()
        };
        let plan = rr::build_live_plan(&song, &state);
        assert!(!plan.ok);
        assert_eq!(plan.why, "no round A");
    }
}

// ---------------------------------------------------------------- RackRenderer.cpp batchable (round 190kz / 190lv)

mod rack_batchable_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{Automation, AutomationLiveSource, ChannelDef, InstrumentKind, MixerTrack, Song};

    struct Fixture {
        song: Song,
        present: Vec<bool>,
        kinds: Vec<InstrumentKind>,
        next_start: Vec<i32>,
        next: Vec<i32>,
        fused: Vec<i32>,
        indegree: Vec<i32>,
        aux: Vec<usize>,
        live: Vec<i32>,
    }

    impl Fixture {
        fn new(channels: usize, tracks: usize) -> Self {
            let mut song = Song::default();
            song.channels.assign(vec![ChannelDef::default(); channels]);
            song.mixer.assign(vec![MixerTrack::default(); tracks]);
            let tasks = channels + tracks - 1;
            Self {
                song,
                present: vec![true; channels],
                kinds: vec![InstrumentKind::Plugin; channels],
                next_start: vec![0; tasks + 1],
                next: Vec::new(),
                fused: vec![-1; tasks],
                indegree: vec![0; tasks],
                aux: vec![0; channels],
                live: Vec::new(),
            }
        }

        fn state(&self) -> rr::BatchableState<'_> {
            rr::BatchableState {
                block_rounds: true,
                has_workers: true,
                worker_count: 1,
                has_buffers: true,
                task_graph_enabled: true,
                graph_ok: true,
                multithread_generators: true,
                multithread_mixer: true,
                chunk_capacity: rr::CHUNK_CAPACITY as i32,
                buffer_frames: rr::CHUNK_CAPACITY as i32,
                zero_block_len: rr::CHUNK_CAPACITY as i32,
                live_rounds: true,
                graph_channels: self.present.len() as i32,
                aux_output_channels: &self.aux,
                unit: rr::UnitParamsState {
                    channel_kinds: &self.kinds,
                    instruments_present: &self.present,
                    mixer_tracks: self.song.mixer.size(),
                    ..Default::default()
                },
                live: rr::LivePlanState {
                    instruments_present: &self.present,
                    live_automations: &self.live,
                    graph_next_start: &self.next_start,
                    graph_next: &self.next,
                    graph_fused: &self.fused,
                    graph_indegree: &self.indegree,
                    ..Default::default()
                },
                ..Default::default()
            }
        }
    }

    fn plain() -> Fixture {
        Fixture::new(3, 2)
    }

    // RackRenderer.cpp batchable: the plain case is batched.
    #[test]
    fn batchable_accepts_a_plain_state() {
        let f = plain();
        let d = rr::batchable(&f.song, 256, &f.state());
        assert!(d.accepted && d.refusal.is_none() && !d.live_batch && d.unit_params_ok);
    }

    // RackRenderer.cpp batchable: the environment and task-graph refusals, in order.
    #[test]
    fn batchable_refuses_off_graph_and_big_blocks() {
        let f = plain();
        let mut s = f.state();
        s.block_rounds = false;
        assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::SwitchedOff));
        let graph_cases: [fn(&mut rr::BatchableState); 9] = [
            |s| s.has_workers = false,
            |s| s.worker_count = 0,
            |s| s.split = true,
            |s| s.own_timeline = true,
            |s| s.has_buffers = false,
            |s| s.task_graph_enabled = false,
            |s| s.graph_ok = false,
            |s| s.multithread_generators = false,
            |s| s.multithread_mixer = false,
        ];
        for (i, bad) in graph_cases.iter().enumerate() {
            let mut s = f.state();
            bad(&mut s);
            assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::NoGraph), "graph case {i}");
        }
        // more samples than a mixer buffer holds
        assert_eq!(rr::batchable(&f.song, rr::CHUNK_CAPACITY as i32 + 1, &f.state()).refusal, Some(rr::BatchRefusal::BigBlock));
        let mut s = f.state();
        s.buffer_frames = 64;
        assert_eq!(rr::batchable(&f.song, 128, &s).refusal, Some(rr::BatchRefusal::BigBlock));
        // the graph's own shape
        let mut s = f.state();
        s.graph_channels = 2;
        assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::NoGraph));
        let mut s = f.state();
        s.live.graph_indegree = &[];
        assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::NoGraph));
        let mut s = f.state();
        s.live.graph_capacity = 1;
        assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::NoGraph));
        let mut f = plain();
        f.aux[1] = 1;
        assert_eq!(rr::batchable(&f.song, 256, &f.state()).refusal, Some(rr::BatchRefusal::NoGraph));
    }

    // RackRenderer.cpp batchable: MIDI between units, own notes, the PDC switch, launchers.
    #[test]
    fn batchable_refuses_midi_launchers_and_bypass() {
        let f = plain();
        let midi_cases: [fn(&mut rr::BatchableState); 6] = [
            |s| s.has_midi_outputs = true,
            |s| s.port_event_channels = 1,
            |s| s.dashboard_channels = 1,
            |s| s.vfx_channels = 1,
            |s| s.has_effect_midi_routes = true,
            |s| s.hardware_midi_channels = 1,
        ];
        for (i, bad) in midi_cases.iter().enumerate() {
            let mut s = f.state();
            bad(&mut s);
            assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::MidiBetweenUnits), "midi case {i}");
        }
        let mut s = f.state();
        s.own_any_on = true;
        assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::MidiBetweenUnits));
        let mut s = f.state();
        s.own_wanted_any = true;
        assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::MidiBetweenUnits));
        let mut s = f.state();
        s.any_bypass_when_idle = true;
        assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::Other));
        let launcher_cases: [fn(&mut rr::BatchableState); 6] = [
            |s| s.launchers = true,
            |s| s.launchers_running = true,
            |s| s.running_launcher = true,
            |s| s.performance_zone = 1,
            |s| s.perf_running = true,
            |s| s.perf_live_any_playing = true,
        ];
        for (i, bad) in launcher_cases.iter().enumerate() {
            let mut s = f.state();
            bad(&mut s);
            assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::Launchers), "launcher case {i}");
        }
    }

    // RackRenderer.cpp batchable: the unit-parameter refusals (bindings, held notes, timed parameters).
    #[test]
    fn batchable_refuses_unit_parameter_cases() {
        let f = plain();
        // a binding that reaches another unit
        let midi = [true, false, false];
        let params = [rr::PluginParamBinding { automation: 0, channel: 0, track: 0, slot: 0, param: lynx_core::midicontrols::CC_BASE }];
        let mut s = f.state();
        s.unit.midi_targets_nonempty = &midi;
        s.unit.plugin_params = &params;
        let d = rr::batchable(&f.song, 256, &s);
        assert_eq!(d.refusal, Some(rr::BatchRefusal::Bindings));
        assert!(!d.unit_params_ok);

        // an effect that follows the held notes, automated
        let effects = vec![vec![rr::EffectUnit { follows_held_notes: true, ..Default::default() }], Vec::new()];
        let auto = vec![vec![[0; lynx_core::song::mixer::MAX_EFFECT_PARAMS]], Vec::new()];
        let mut s = f.state();
        s.unit.effects = &effects;
        s.unit.effect_param_auto = &auto;
        assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::HeldNotes));

        // an editor previewing that slot's settings
        let mut s = f.state();
        s.unit.effects = &effects;
        s.override_params = true;
        s.override_track = 0;
        s.override_slot = 0;
        assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::HeldNotes));

        // a bound instrument with sample-accurate parameters
        let timed = [true, false, false];
        let params = [rr::PluginParamBinding { automation: 0, channel: 0, track: 0, slot: 0, param: 10 }];
        let mut s = f.state();
        s.unit.instrument_takes_timed = &timed;
        s.unit.plugin_params = &params;
        s.sample_accurate_automation = true;
        assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::TimedParams));
        s.sample_accurate_automation = false;
        assert!(rr::batchable(&f.song, 256, &s).accepted);
    }

    // RackRenderer.cpp batchable: live controllers only in two rounds the live plan proves exact.
    #[test]
    fn batchable_handles_live_controllers() {
        let mut f = plain();
        f.song.automations.push(Automation { source: AutomationLiveSource { channel: 0, ..Default::default() }, ..Default::default() });
        let live = [0];
        let mut s = f.state();
        s.live.live_automations = &live;
        s.live_rounds = false;
        assert_eq!(rr::batchable(&f.song, 256, &s).refusal, Some(rr::BatchRefusal::LiveControllers));
        s.live_rounds = true;
        let d = rr::batchable(&f.song, 256, &s);
        assert!(d.accepted && d.live_batch && d.live_plan_ok && d.live_plan_why.is_empty());
        // a source that is not a task: the plan refuses it
        f.song.automations[0] = Automation { source: AutomationLiveSource { track: 0, ..Default::default() }, ..Default::default() };
        let mut s = f.state();
        s.live.live_automations = &live;
        let d = rr::batchable(&f.song, 256, &s);
        assert_eq!(d.refusal, Some(rr::BatchRefusal::LiveControllers));
        assert!(!d.live_plan_ok);
        assert_eq!(d.live_plan_why, "a source that is not a task (the Master, an empty slot, a channel past the graph)");
    }
}

// ---------------------------------------------------------------- RackRenderer.cpp plan cache / runtime plan application

mod rack_batch_apply_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{Automation, AutomationLiveSource, ChannelDef, InstrumentKind, MixerTrack, Song};

    fn song() -> Song {
        let mut song = Song::default();
        song.channels.assign(vec![ChannelDef::default(); 3]);
        song.mixer.assign(vec![MixerTrack::default(); 2]);
        song
    }

    // RackRenderer.cpp batchable: unitParamsOk / livePlanOk are rebuilt only when the state's serial changes.
    #[test]
    fn plan_cache_rebuilds_only_on_a_new_serial() {
        let song = song();
        let present = [true, true, true];
        let kinds = [InstrumentKind::Plugin; 3];
        let next_start = vec![0; 5];
        let next: Vec<i32> = Vec::new();
        let fused = vec![-1; 4];
        let indegree = vec![0; 4];
        let unit = rr::UnitParamsState { channel_kinds: &kinds, instruments_present: &present, mixer_tracks: 2, ..Default::default() };
        let live = rr::LivePlanState {
            instruments_present: &present,
            graph_next_start: &next_start,
            graph_next: &next,
            graph_fused: &fused,
            graph_indegree: &indegree,
            ..Default::default()
        };
        let mut cache = rr::BatchPlanCache::default();
        assert!(cache.ensure(7, &song, &unit, &live));
        assert!(cache.unit_params_ok && !cache.live_plan_ok && cache.live_plan.is_none());
        assert!(cache.unit_params.params.is_empty());
        // the same serial with other inputs: the plans stay
        let params = [rr::PluginParamBinding { automation: 0, channel: 0, track: 0, slot: 0, param: 10 }];
        let changed = rr::UnitParamsState { plugin_params: &params, ..unit };
        assert!(!cache.ensure(7, &song, &changed, &live));
        assert!(cache.unit_params.params.is_empty());
        // a new serial rebuilds
        assert!(cache.ensure(8, &song, &changed, &live));
        assert_eq!(cache.unit_params.params.len(), 1);
    }

    // RackRenderer.cpp batchable: a live state keeps the live plan in the cache, one without live sources does not.
    #[test]
    fn plan_cache_keeps_the_live_plan() {
        let mut song = song();
        song.automations.push(Automation { source: AutomationLiveSource { channel: 0, ..Default::default() }, ..Default::default() });
        let present = [true, true, true];
        let kinds = [InstrumentKind::Plugin; 3];
        let next_start = vec![0; 5];
        let next: Vec<i32> = Vec::new();
        let fused = vec![-1; 4];
        let indegree = vec![0; 4];
        let live_slots = [0];
        let unit = rr::UnitParamsState { channel_kinds: &kinds, instruments_present: &present, mixer_tracks: 2, ..Default::default() };
        let live = rr::LivePlanState {
            instruments_present: &present,
            live_automations: &live_slots,
            graph_next_start: &next_start,
            graph_next: &next,
            graph_fused: &fused,
            graph_indegree: &indegree,
            ..Default::default()
        };
        let mut cache = rr::BatchPlanCache::default();
        assert!(cache.ensure(1, &song, &unit, &live));
        assert!(cache.live_plan_ok);
        assert!(cache.live_plan.as_ref().is_some_and(|p| p.ok && p.in_a[0]));
    }

    // RackRenderer.cpp applyUnitParams: a piece's unit applies its own bindings, in order, only when it has them.
    #[test]
    fn apply_unit_params_selects_the_units_bindings() {
        let present = [true, true];
        let kinds = [InstrumentKind::Plugin, InstrumentKind::Plugin];
        let effects = vec![Vec::new(), vec![rr::EffectUnit::default()]];
        let params = [
            rr::PluginParamBinding { automation: 0, channel: 1, track: 0, slot: 0, param: 0 },
            rr::PluginParamBinding { automation: 1, channel: -1, track: 1, slot: 0, param: 0 },
            rr::PluginParamBinding { automation: 2, channel: 0, track: 0, slot: 0, param: 0 },
            rr::PluginParamBinding { automation: 3, channel: 1, track: 0, slot: 0, param: 0 },
        ];
        let state = rr::UnitParamsState {
            channel_kinds: &kinds,
            instruments_present: &present,
            mixer_tracks: 2,
            effects: &effects,
            plugin_params: &params,
            ..Default::default()
        };
        let plan = rr::build_unit_params(&state);
        assert_eq!(rr::apply_unit_params(&plan, 0, true), &[2]);
        assert_eq!(rr::apply_unit_params(&plan, 1, true), &[0, 3]);
        assert_eq!(rr::apply_unit_params(&plan, rr::MAX_RENDER_CHANNELS as i32 + 1, true), &[1]);
        assert!(rr::apply_unit_params(&plan, 1, false).is_empty());
        assert!(rr::apply_unit_params(&plan, -1, true).is_empty());
        assert!(rr::apply_unit_params(&plan, 10_000, true).is_empty());
    }

    // RackRenderer.cpp writeLiveValue: an unsent control writes NaN, a sent one the mapped output, and a NaN slot
    // (the control's own value) is left alone.
    #[test]
    fn write_live_value_follows_the_source_view() {
        let mut automation = Automation::default();
        let mut value = 0.25f32;
        rr::write_live_value(&mut value, &automation, true, 0.8);
        assert!((value - 0.8).abs() < 1e-6);
        rr::write_live_value(&mut value, &automation, false, 0.8);
        assert!(value.is_nan());
        value = f32::NAN;
        rr::write_live_value(&mut value, &automation, true, 0.5);
        assert!(value.is_nan());
        // the automation's curve maps the output
        automation.curve = vec![0.0, 0.5, 1.0];
        value = 0.0;
        rr::write_live_value(&mut value, &automation, true, 0.25);
        assert!((value - 0.25).abs() < 1e-6);
    }
}

// ---------------------------------------------------------------- RackRenderer.cpp automation PDC compensation

mod rack_compensation_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{Automation, AutomationPoint, Clip, ClipKind, Song};

    fn ramp_song() -> Song {
        let mut song = Song::default();
        song.automations.push(Automation {
            points: vec![
                AutomationPoint { tick: 0, value: 0.2, ..Default::default() },
                AutomationPoint { tick: 100, value: 0.8, ..Default::default() },
            ]
            .into(),
            ..Default::default()
        });
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 0, start: 0, length: 200, ..Default::default() });
        song
    }

    fn view<'a>(clips: &'a [Vec<usize>], triggers: &'a [Vec<Clip>]) -> rr::AutomationClipsView<'a> {
        rr::AutomationClipsView { groups: &[], automation_clips: clips, trigger_clips: triggers }
    }

    // RackRenderer.cpp compensatedAutomation: the value at the tick the insert's input was played.
    #[test]
    fn compensated_automation_reads_the_earlier_tick() {
        let song = ramp_song();
        let clips = vec![vec![0usize]];
        let triggers = vec![Vec::new()];
        let v = view(&clips, &triggers);
        let slot_input = vec![vec![10]];
        let level_lag = [10];
        let values = [0.5];
        let c = rr::Compensation { ticks_per_sample: 1.0, tick: 100.0, slot_input: &slot_input, level_lag: &level_lag, values: &values };
        let expected = rr::automation_value_at(&song, 0, 90.0, -1.0, &[], &clips, &triggers);
        let got = rr::compensated_automation(&song, &c, &v, 0, 0, 0, 0.9);
        assert!((got - expected).abs() < 1e-6);
        assert!(got < 0.9); // the later part of the ramp is higher
    }

    // RackRenderer.cpp compensatedAutomation: every guard returns `current`.
    #[test]
    fn compensated_automation_keeps_current_when_it_cannot_compensate() {
        let song = ramp_song();
        let clips = vec![vec![0usize]];
        let triggers = vec![Vec::new()];
        let v = view(&clips, &triggers);
        let slot_input = vec![vec![10]];
        let level_lag = [10];
        let values = [0.5];
        let c = rr::Compensation { ticks_per_sample: 1.0, tick: 100.0, slot_input: &slot_input, level_lag: &level_lag, values: &values };
        assert_eq!(rr::compensated_automation(&song, &c, &v, -1, 0, 0, 0.9), 0.9);
        assert!(rr::compensated_automation(&song, &c, &v, 0, 0, 0, f32::NAN).is_nan());
        // no positional clip
        let empty: Vec<Vec<usize>> = vec![Vec::new()];
        let no = view(&empty, &triggers);
        assert_eq!(rr::compensated_automation(&song, &c, &no, 0, 0, 0, 0.9), 0.9);
        // no lag, a stopped clock, no rate
        let zero = vec![vec![0]];
        let c0 = rr::Compensation { slot_input: &zero, ..c };
        assert_eq!(rr::compensated_automation(&song, &c0, &v, 0, 0, 0, 0.9), 0.9);
        let c1 = rr::Compensation { tick: -1.0, ..c };
        assert_eq!(rr::compensated_automation(&song, &c1, &v, 0, 0, 0, 0.9), 0.9);
        let c2 = rr::Compensation { ticks_per_sample: 0.0, ..c };
        assert_eq!(rr::compensated_automation(&song, &c2, &v, 0, 0, 0, 0.9), 0.9);
        // the slot's value was never evaluated
        let nan_values = [f32::NAN];
        let c3 = rr::Compensation { values: &nan_values, ..c };
        assert_eq!(rr::compensated_automation(&song, &c3, &v, 0, 0, 0, 0.9), 0.9);
        // track / slot out of range
        assert_eq!(rr::compensated_automation(&song, &c, &v, 0, 1, 0, 0.9), 0.9);
        assert_eq!(rr::compensated_automation(&song, &c, &v, 0, 0, 1, 0.9), 0.9);
    }

    // RackRenderer.cpp automatedLevel: the mixer level lag only with "compensate mixer levels".
    #[test]
    fn automated_level_uses_the_level_lag_with_the_option() {
        let song = ramp_song();
        let clips = vec![vec![0usize]];
        let triggers = vec![Vec::new()];
        let v = view(&clips, &triggers);
        let slot_input = vec![vec![0]];
        let level_lag = [10];
        let values = [0.5];
        let c = rr::Compensation { ticks_per_sample: 1.0, tick: 100.0, slot_input: &slot_input, level_lag: &level_lag, values: &values };
        let expected = rr::automation_value_at(&song, 0, 90.0, -1.0, &[], &clips, &triggers);
        assert!((rr::automated_level(&song, &c, &v, 0, 0.1, 0) - expected).abs() < 1e-6);
        // no option: the plain automated value
        let mut plain = song.clone();
        plain.compensate_mixer_levels = false;
        assert_eq!(rr::automated_level(&plain, &c, &v, 0, 0.1, 0), 0.5);
        // no lag for the track
        let no_lag = [0];
        let c0 = rr::Compensation { level_lag: &no_lag, ..c };
        assert_eq!(rr::automated_level(&song, &c0, &v, 0, 0.1, 0), 0.5);
        // a track past the lag table
        assert_eq!(rr::automated_level(&song, &c, &v, 0, 0.1, 1), 0.5);
    }
}

// ---------------------------------------------------------------- RackRenderer.cpp namespace helpers
// (tests/Perf190ofTests.inc latencies_differ, tests/Rea149Tests.inc manual latency,
//  tests/Small190ghTests.inc linearSong, tests/Warp190ikTests.inc tempofollow)

mod rack_namespace_helpers_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{ChannelDef, EffectKind, MixerTrack, PluginRef};

    #[test]
    fn tempofollow_defaults_on_and_toggles() {
        assert!(rr::tempofollow::enabled());
        rr::tempofollow::set_enabled(false);
        assert!(!rr::tempofollow::enabled());
        rr::tempofollow::set_enabled(true);
        assert!(rr::tempofollow::enabled());
    }

    #[test]
    fn same_plugin_processing_reads_only_the_creation_options() {
        let a = PluginRef::default();
        assert!(rr::same_plugin_processing(&a, &PluginRef::default()));
        // every listed option forces a recreate when it alone changes
        let mut flips: Vec<Box<dyn Fn(&mut PluginRef)>> = vec![
            Box::new(|p| p.fixed_buffers = !p.fixed_buffers),
            Box::new(|p| p.separate_process = !p.separate_process),
            Box::new(|p| p.max_size_buffers = !p.max_size_buffers),
            Box::new(|p| p.host_max_buffer = !p.host_max_buffer),
            Box::new(|p| p.bit_size += 1),
            Box::new(|p| p.release_velocity = !p.release_velocity),
            Box::new(|p| p.send_bend_range = !p.send_bend_range),
            Box::new(|p| p.bend_range += 1),
            Box::new(|p| p.mod_x_aftertouch = !p.mod_x_aftertouch),
            Box::new(|p| p.all_notes_off_on_stop = !p.all_notes_off_on_stop),
            Box::new(|p| p.reset_on_flush = !p.reset_on_flush),
            Box::new(|p| p.send_loop_position = !p.send_loop_position),
            Box::new(|p| p.mpe = !p.mpe),
            Box::new(|p| p.dpi_aware = !p.dpi_aware),
        ];
        for flip in flips.drain(..) {
            let mut b = PluginRef::default();
            flip(&mut b);
            assert!(!rr::same_plugin_processing(&a, &b));
        }
        // unlisted fields (threaded, midi ports, latency override, name...) do not
        let mut b = PluginRef::default();
        b.threaded = !b.threaded;
        b.midi_in_port = 3;
        b.latency_override_ms = 10.0;
        b.name = "Other".into();
        assert!(rr::same_plugin_processing(&a, &b));
    }

    #[test]
    fn same_hosted_plugin_keeps_its_instance_or_its_saved_state() {
        let mut before = ChannelDef::default();
        before.instance.id = 7;
        before.plugin.state = "settings".into();
        // same instance tag: the song's saved state may have moved on (an edit, an undo)
        let mut edited = before.clone();
        edited.plugin.state = "edited".into();
        assert!(rr::same_hosted_plugin(&before, &edited));
        // another unit in the same place: only the same saved state keeps the running plugin
        let mut replaced = ChannelDef { instance: Default::default(), ..before.clone() };
        assert!(rr::same_hosted_plugin(&before, &replaced));
        replaced.plugin.state = "other".into();
        assert!(!rr::same_hosted_plugin(&before, &replaced));
        // the same template over an effect slot
        let mut slot_before = lynx_core::song::mixer::EffectSlot::default();
        slot_before.instance.id = 9;
        slot_before.plugin.state = "s".into();
        let mut slot_now = slot_before.clone();
        slot_now.plugin.state = "changed".into();
        assert!(rr::same_hosted_plugin(&slot_before, &slot_now));
        slot_now.instance.id = 10;
        assert!(!rr::same_hosted_plugin(&slot_before, &slot_now));
    }

    #[test]
    fn buffer_needs_clamps_channels_and_tracks() {
        assert_eq!(rr::buffer_needs(3, 5, 4), (3, 4));
        assert_eq!(rr::buffer_needs(5, 3, 0), (3, 1)); // no mixer yet: still one track buffer
        assert_eq!(rr::buffer_needs(0, 0, 9), (1, 9)); // no channels: one channel buffer
        assert_eq!(rr::buffer_needs(5000, 5000, 5000), (1024, 501));
        assert_eq!(rr::buffer_needs(1024, 1024, 501), (1024, 501));
    }

    #[test]
    fn linear_song_tick_wraps_unless_the_song_plays_on() {
        let live = rr::LiveInput { linear_song: true, ..Default::default() };
        let wrapped = rr::LiveInput::default();
        // past the end (length 8 bars of PPQ): linear holds the end position, the others wrap
        assert_eq!(rr::linear_song_tick(Some(&live), 12.0, 8.0), 12.0);
        assert_eq!(rr::linear_song_tick(Some(&wrapped), 12.0, 8.0), 4.0);
        assert_eq!(rr::linear_song_tick(None, 12.0, 8.0), 4.0);
        assert_eq!(rr::linear_song_tick(None, -3.0, 8.0), 0.0);
        assert_eq!(rr::linear_song_tick(Some(&live), -3.0, 8.0), 0.0);
        assert_eq!(rr::linear_song_tick(None, 8.0, 8.0), 0.0);
    }

    #[test]
    fn silent_block_needs_both_sides_exactly_zero() {
        assert!(rr::is_silent_block(&[0.0, 0.0], &[0.0, 0.0], 2));
        assert!(rr::is_silent_block(&[1.0], &[1.0], 0));
        assert!(!rr::is_silent_block(&[0.0, 1.0], &[0.0, 0.0], 2));
        assert!(!rr::is_silent_block(&[0.0, 0.0], &[0.0, -1.0], 2));
        // != 0 is true for a NaN, as in the C++: a NaN block is not silent
        assert!(!rr::is_silent_block(&[f32::NAN], &[0.0], 1));
        assert!(rr::is_silent_block(&[9.0, 0.0], &[9.0, 0.0], 1) == false);
        assert!(rr::is_silent_block(&[0.0, 9.0], &[0.0, 9.0], 1));
    }

    #[test]
    fn silenced_insert_meters_unless_a_slot_reaches_outside() {
        let track = |kinds: &[EffectKind]| {
            let mut t = MixerTrack::default();
            t.effects.assign(kinds.iter().map(|&kind| lynx_core::song::EffectSlot { kind, ..Default::default() }).collect());
            t
        };
        assert!(rr::can_meter_silenced(&track(&[])));
        assert!(rr::can_meter_silenced(&track(&[EffectKind::Compressor, EffectKind::Patcher])));
        for kind in [EffectKind::HardwareInsert, EffectKind::FormulaController, EffectKind::XyController, EffectKind::XyzController, EffectKind::ControlSurface, EffectKind::PeakController] {
            assert!(!rr::can_meter_silenced(&track(&[kind])), "{kind:?}");
        }
        // a Patcher holding a Hardware Insert reaches outside too
        let mut patcher = lynx_core::song::EffectSlot { kind: EffectKind::Patcher, ..Default::default() };
        patcher.patcher.nodes.push(lynx_core::song::mixer::PatchNode { effect: lynx_core::song::EffectSlot { kind: EffectKind::HardwareInsert, ..Default::default() }, ..Default::default() });
        let mut t = MixerTrack::default();
        t.effects.assign(vec![patcher]);
        assert!(!rr::can_meter_silenced(&t));
    }

    fn unit(reported: i32) -> rr::LatencyUnit<'static> {
        rr::LatencyUnit { reported, plugin: None }
    }

    #[test]
    fn latencies_differ_matches_the_cpp_poll() {
        // Perf190ofTests.inc: the current list does not differ; one more, one less, or an extra entry does.
        let channels = [unit(0), unit(12)];
        let slots = [unit(300), unit(0)];
        let tracks: &[&[rr::LatencyUnit]] = &[&slots];
        let list = rr::current_latencies(&channels, tracks, &[], 44100.0);
        assert_eq!(list, vec![0, 12, 300, 0]);
        assert!(!rr::latencies_differ(&channels, tracks, &[], 44100.0, &list));
        let mut other = list.clone();
        *other.last_mut().unwrap() += 1;
        assert!(rr::latencies_differ(&channels, tracks, &[], 44100.0, &other));
        other = list[..list.len() - 1].to_vec();
        assert!(rr::latencies_differ(&channels, tracks, &[], 44100.0, &other));
        other = list.clone();
        other.push(0);
        assert!(rr::latencies_differ(&channels, tracks, &[], 44100.0, &other));
        assert!(rr::latencies_differ(&channels, tracks, &[], 44100.0, &[]));
        // no units at all: an empty known list does not differ
        assert!(!rr::latencies_differ(&[], &[], &[], 44100.0, &[]));
    }

    #[test]
    fn manual_latency_replaces_the_reported_one_and_bypass_counts_zero() {
        // Rea149Tests.inc: a plugin channel's latencyOverrideMs of 10 at 48 kHz is 480 samples.
        let mut plugin = PluginRef::default();
        plugin.latency_override_ms = 10.0;
        let channels = [rr::LatencyUnit { reported: 5, plugin: Some(&plugin) }];
        assert_eq!(rr::current_latencies(&channels, &[], &[], 48000.0), vec![480]);
        assert_eq!(rr::manual_plugin_latency(&plugin, 5, 48000.0), 480);
        plugin.latency_override_ms = -1.0;
        assert_eq!(rr::manual_plugin_latency(&plugin, 5, 48000.0), 5);
        // lround: halves round away from zero (0.5 ms at 44100 = 22.05 -> 22; 1.5 ms = 66.15 -> 66)
        plugin.latency_override_ms = 0.5;
        assert_eq!(rr::manual_plugin_latency(&plugin, 0, 44100.0), 22);
        // a low-latency-bypassed slot counts 0, its neighbour keeps its latency
        let slots = [unit(64), unit(32)];
        let tracks: &[&[rr::LatencyUnit]] = &[&slots];
        assert_eq!(rr::current_latencies(&[], tracks, &[0b01], 44100.0), vec![0, 32]);
        assert!(rr::low_latency_bypassed(&[0b101], 0, 2));
        assert!(!rr::low_latency_bypassed(&[0b101], 0, 1));
        assert!(!rr::low_latency_bypassed(&[0b101], 1, 0));
        assert!(!rr::low_latency_bypassed(&[0b101], -1, 0));
        assert!(!rr::low_latency_bypassed(&[], 0, 0));
    }
}

// ---------------------------------------------------------------- LowLatency.h (tests/AudioX190aqTests.inc)
mod low_latency_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{EffectKind, InputMonitor, MixerSend, Song};
    use lynx_core::song::mixer::RecordSource;

    fn slot() -> lynx_core::song::EffectSlot {
        lynx_core::song::EffectSlot { kind: EffectKind::Plugin, ..Default::default() }
    }

    /// `audiox190aq::lowLatencySong`: the Master and inserts 1..4; insert 1 has a device input, records
    /// "External input only", does not go to the Master but sends to the bus (insert 2); latent slots on
    /// inserts 1 (two: latent + EQ), 2, 0 and 3.
    fn low_latency_song() -> Song {
        let mut s = Song::default();
        s.mixer.assign(Song::default_mixer(4));
        s.mixer[1].input_channel = 0;
        s.mixer[1].record_source = RecordSource::ExternalInput;
        s.mixer[1].effects.push(slot());
        s.mixer[1].effects.push(lynx_core::song::EffectSlot { kind: EffectKind::Eq, ..Default::default() });
        s.mixer[1].to_master = false;
        s.mixer[1].sends.push(MixerSend { target: 2, level: 1.0, pre: false });
        s.mixer[2].effects.push(slot());
        s.mixer[0].effects.push(slot());
        s.mixer[3].effects.push(slot());
        s
    }

    #[test]
    fn bypass_tracks_chooses_the_live_path() {
        let s = low_latency_song();
        // nothing armed or monitored: nothing bypassed; armed without an audio input is not live either
        assert!(rr::low_latency_bypass_tracks(&s, &[]).is_empty());
        assert!(rr::low_latency_bypass_tracks(&s, &[3]).is_empty());
        assert!(!rr::low_latency_is_live(&s, 0, &[0]) && !rr::low_latency_is_live(&s, 9, &[9]));
        // insert 1 armed: itself, its bus and the Master; inserts 3 and 4 are not on its path
        assert_eq!(rr::low_latency_bypass_tracks(&s, &[1]), vec![1, 1, 1, 0, 0]);
        assert_eq!(rr::low_latency_reach_of(&s, 1), vec![1, 0, 1, 0, 0]);
        // monitoring "On" does the same without the arm switch; the other modes need the insert armed
        let mut m = s.clone();
        m.mixer[1].monitor = InputMonitor::On;
        assert_eq!(rr::low_latency_bypass_tracks(&m, &[]), vec![1, 1, 1, 0, 0]);
        m.mixer[1].monitor = InputMonitor::Off;
        assert!(rr::low_latency_bypass_tracks(&m, &[]).is_empty());
        m.mixer[1].monitor = InputMonitor::WhenArmed;
        assert!(rr::low_latency_bypass_tracks(&m, &[]).is_empty());
        assert_eq!(rr::low_latency_bypass_tracks(&m, &[1]), vec![1, 1, 1, 0, 0]);
    }

    #[test]
    fn bypass_tracks_keeps_what_a_take_records() {
        let s = low_latency_song();
        // a take tapped after the slots keeps the insert's own slots (FL's default "Post EQ")
        for source in [RecordSource::PostEffects, RecordSource::PostEq, RecordSource::PostLevel, RecordSource::PostTrack] {
            let mut m = s.clone();
            m.mixer[1].record_source = source;
            assert_eq!(rr::low_latency_bypass_tracks(&m, &[1]), vec![1, 0, 1, 0, 0], "{source:?}");
        }
        let mut m = s.clone();
        m.mixer[1].record_source = RecordSource::ExternalAndMixer; // tapped before its slots
        assert_eq!(rr::low_latency_bypass_tracks(&m, &[1]), vec![1, 1, 1, 0, 0]);
        // an armed bus that records what insert 1 sends it keeps insert 1's slots (and its own when tapped after them)
        m = s.clone();
        m.mixer[2].input_channel = 1;
        m.mixer[2].record_source = RecordSource::ExternalAndMixer;
        assert_eq!(rr::low_latency_bypass_tracks(&m, &[1, 2]), vec![1, 0, 1, 0, 0]);
        m.mixer[2].record_source = RecordSource::PostEq;
        assert_eq!(rr::low_latency_bypass_tracks(&m, &[1, 2]), vec![1, 0, 0, 0, 0]);
        m.mixer[2].record_source = RecordSource::ExternalInput; // the bus's take is its device input alone
        assert_eq!(rr::low_latency_bypass_tracks(&m, &[1, 2]), vec![1, 1, 1, 0, 0]);
    }

    #[test]
    fn bypass_tracks_level_zero_send_is_not_a_path() {
        let mut m = low_latency_song();
        m.mixer[1].sends.push(MixerSend { target: 4, level: 0.0, pre: false });
        assert_eq!(rr::low_latency_bypass_tracks(&m, &[1]), vec![1, 1, 1, 0, 0]);
        m.mixer[1].sends.last_mut().unwrap().level = 0.5;
        assert_eq!(rr::low_latency_bypass_tracks(&m, &[1]), vec![1, 1, 1, 0, 1]);
    }

    #[test]
    fn slot_masks_bypass_only_latency_adding_active_slots() {
        let s = low_latency_song();
        // instruments [0, 0], then slots: Master [60], insert 1 [100, 0 (the EQ)], insert 2 [40], insert 3 [25]
        let all = [0, 0, 60, 100, 0, 40, 25];
        let counts = [1, 2, 1, 1, 0];
        let (masks, saved) = rr::low_latency_slot_masks(&s, &[1, 1, 1, 0, 0], &all, 2, &counts);
        assert_eq!(masks, vec![1, 1, 1, 0, 0]);
        assert_eq!(saved[1][0], 100);
        assert_eq!(saved[2][0], 40);
        assert_eq!(saved[0][0], 60);
        assert!(rr::low_latency_bypassed(&masks, 1, 0) && !rr::low_latency_bypassed(&masks, 1, 1)); // the EQ stays
        // nothing live: both lists come back empty, as the C++ clears them
        let (masks, saved) = rr::low_latency_slot_masks(&s, &[], &all, 2, &counts);
        assert!(masks.is_empty() && saved.is_empty());
        // a disabled slot is not bypassed, though its latency is positive
        let mut m = s.clone();
        m.mixer[1].effects[0].enabled = false;
        let (masks, _) = rr::low_latency_slot_masks(&m, &[1, 1, 1, 0, 0], &all, 2, &counts);
        assert_eq!(masks, vec![1, 0, 1, 0, 0]);
    }
}

// ---------------------------------------------------------------- RackRenderer.cpp environment switches
mod rack_env_switch_tests {
    use crate::rack_render as rr;

    #[test]
    fn c_atoi_reads_the_digit_prefix() {
        assert_eq!(rr::c_atoi(""), 0);
        assert_eq!(rr::c_atoi("abc"), 0);
        assert_eq!(rr::c_atoi("0"), 0);
        assert_eq!(rr::c_atoi("1"), 1);
        assert_eq!(rr::c_atoi("-2"), -2);
        assert_eq!(rr::c_atoi("+3x"), 3);
        assert_eq!(rr::c_atoi("  12ab"), 12);
        assert_eq!(rr::c_atoi("  -7 "), -7);
        assert_eq!(rr::c_atoi("\t\n 42"), 42);
        assert_eq!(rr::c_atoi("-"), 0);
        assert_eq!(rr::c_atoi("  -0"), 0);
        assert_eq!(rr::c_atoi("2147483648"), i32::MAX); // overflow saturates (undefined in C)
        assert_eq!(rr::c_atoi("-9999999999"), i32::MIN);
    }

    #[test]
    fn env_flag_on_unset_is_on_and_zero_is_off() {
        assert!(rr::env_flag_on(None));
        assert!(!rr::env_flag_on(Some("0")));
        assert!(!rr::env_flag_on(Some("0x"))); // atoi("0x") == 0
        assert!(!rr::env_flag_on(Some("off"))); // atoi("off") == 0
        assert!(!rr::env_flag_on(Some("")));
        assert!(rr::env_flag_on(Some("1")));
        assert!(rr::env_flag_on(Some("2")));
        assert!(rr::env_flag_on(Some("-1")));
        assert!(rr::env_flag_on(Some(" 1")));
        // the cached getters answer (against whatever env this process has)
        let _ = rr::adaptive_threads();
        let _ = rr::task_graph_enabled();
        let _ = rr::autotime_clock_nearest();
        let _ = rr::profile_thread_cpu();
        let _ = rr::parallel_keyshifts();
        let _ = rr::fl_ticks_grid();
    }

    #[test]
    fn parallel_keyshift_checks_only_the_first_character() {
        assert!(!rr::parallel_keyshift_disabled_from(None));
        assert!(rr::parallel_keyshift_disabled_from(Some("0")));
        assert!(rr::parallel_keyshift_disabled_from(Some("01")));
        assert!(!rr::parallel_keyshift_disabled_from(Some("")));
        assert!(!rr::parallel_keyshift_disabled_from(Some("1")));
        assert!(!rr::parallel_keyshift_disabled_from(Some(" 0")));
    }

    #[test]
    fn autotime_clock_and_profile_cpu_laws() {
        assert!(rr::autotime_clock_nearest_from(Some("nearest")));
        assert!(!rr::autotime_clock_nearest_from(Some("Nearest")));
        assert!(!rr::autotime_clock_nearest_from(Some("nearest ")));
        assert!(!rr::autotime_clock_nearest_from(None));
        // LYNX_PROFILE_CPU is presence-only in the C++: even "0" turns it on
        assert!(!rr::profile_thread_cpu_from(None));
        assert!(rr::profile_thread_cpu_from(Some("0")));
        assert!(rr::profile_thread_cpu_from(Some("")));
    }
}

// ---------------------------------------------------------------- polyMode (RackRenderer.cpp / ChannelPoly.h)
mod poly_mode_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{ChannelDef, InstrumentKind};

    #[test]
    fn poly_mode_defaults_are_the_cpp_structs() {
        let m = rr::PolyMode::default();
        assert_eq!(m, rr::PolyMode { mono: false, porta: false, porta_beats: 0.125, arpeggiator: false, echo: false, slides: true, glides_in: true });
    }

    #[test]
    fn poly_mode_reads_the_channel_and_the_instrument_answers() {
        let mut c = ChannelDef::default(); // the Synth: its own Mono / Porta are left to it
        c.synth.mono = true;
        c.synth.porta = true;
        c.synth.porta_beats = 0.25;
        let m = rr::poly_mode(&c, true, false);
        assert!(!m.mono); // synth: not handled here
        assert!(m.porta && m.porta_beats == 0.25);
        assert!(!m.arpeggiator && !m.echo);
        assert!(m.slides && !m.glides_in); // straight from the instrument
        // another kind with Mono on: handled here
        c.instrument = InstrumentKind::Sampler;
        c.misc.mono = true;
        c.sampler.porta = true;
        c.sampler.porta_beats = 0.5;
        let m = rr::poly_mode(&c, false, true);
        assert!(m.mono && m.porta && m.porta_beats == 0.5);
        assert!(!m.slides && m.glides_in);
        // arpeggiator direction and echo feedback switch their flags
        c.arp.direction = 1;
        c.misc.echo.feedback = 0.1;
        let m = rr::poly_mode(&c, true, true);
        assert!(m.arpeggiator && m.echo);
        c.misc.echo.feedback = 0.0;
        assert!(!rr::poly_mode(&c, true, true).echo);
    }
}

// ---------------------------------------------------------------- RackRenderer.cpp: hostsPlugins / rebuildsInside,
// meterPower, stretchRequestKey / stretchDeferrable (tests/StretchDefer190unTests.inc request_key)

mod rack_stretch_key_tests {
    use crate::rack_render as rr;
    use lynx_core::song::{ChannelDef, EffectKind, InstrumentKind, StretchMethod, WarpPoint};

    fn clip() -> ChannelDef {
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::AudioClip;
        c.sample_path = "/a.wav".into();
        c.sampler.keep_pitch = true;
        c.sampler.stretch_beats = 8.0;
        c.sampler.warp = vec![WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: 4.0, beats: 8.0 }];
        c
    }

    #[test]
    fn request_key_follows_everything_the_stretch_depends_on_and_nothing_else() {
        // StretchDefer190unTests.inc: stretch190un_request_key
        let c = clip();
        let base = rr::stretch_request_key(&c, 120.0);
        assert_eq!(rr::stretch_request_key(&c, 120.0), base);
        assert_ne!(rr::stretch_request_key(&c, 120.5), base);
        let mut d = c.clone();
        d.name = "other name".into();
        d.volume = 0.3;
        assert_eq!(rr::stretch_request_key(&d, 120.0), base);
        d = c.clone();
        d.sampler.warp[1].beats = 8.5;
        assert_ne!(rr::stretch_request_key(&d, 120.0), base);
        d = c.clone();
        d.sampler.stretch_method = StretchMethod::Beats;
        assert_ne!(rr::stretch_request_key(&d, 120.0), base);
        d = c.clone();
        d.sampler.warp_modes.tones_grain = 50.0;
        assert_ne!(rr::stretch_request_key(&d, 120.0), base);
        d = c.clone();
        d.sampler.precompute.normalize = true;
        assert_ne!(rr::stretch_request_key(&d, 120.0), base);
        // the region the span is cut from, the loop override and the poly edits are part of a clip's key too
        d = c.clone();
        d.sampler.region_start = 0.25;
        assert_eq!(rr::stretch_request_key(&d, 120.0), base); // an audio clip stretches its whole region
        d.sampler.loop_start = 10;
        d.sampler.loop_end = 20;
        assert_ne!(rr::stretch_request_key(&d, 120.0), base);
        d = c.clone();
        d.poly_edit = vec![1, 2, 3];
        assert_ne!(rr::stretch_request_key(&d, 120.0), base);
        assert_eq!(rr::stretch_request_key(&d, 120.0), rr::stretch_request_key(&d, 120.0));
    }

    #[test]
    fn deferrable_only_for_a_single_file_sample_like_channel_that_gains_a_stretch() {
        let c = clip();
        assert!(rr::stretch_deferrable(&c, &c));
        let mut d = c.clone();
        d.sampler.keep_pitch = false;
        assert!(!rr::stretch_deferrable(&c, &d)); // (keep pitch turned off: nothing to render, built at once)
        assert!(rr::stretch_deferrable(&d, &c)); // (turned on — Auto-warp: its first stretch may render while the clip plays on)
        d.sampler.keep_pitch = true;
        d.sampler.stretch_beats = 0.0;
        assert!(!rr::stretch_deferrable(&d, &c)); // (kept its pitch with no Time: not this path)
        d = c.clone();
        d.sample_path = "/b.wav".into();
        assert!(!rr::stretch_deferrable(&c, &d));
        // a sampler is sample-like too; zones, the FLM modules and another kind are not
        let mut s = c.clone();
        s.instrument = InstrumentKind::Sampler;
        assert!(rr::stretch_deferrable(&s, &s));
        let mut z = s.clone();
        z.zones.push(Default::default());
        assert!(!rr::stretch_deferrable(&z, &z));
        let mut flm = s.clone();
        flm.model_params = vec![1902.0; 10];
        assert!(!rr::stretch_deferrable(&flm, &flm));
        let mut dw = s.clone();
        dw.model_params = vec![1901.0; 37];
        assert!(!rr::stretch_deferrable(&dw, &dw));
        let mut synth = c.clone();
        synth.instrument = InstrumentKind::Synth;
        assert!(!rr::stretch_deferrable(&synth, &synth));
        assert!(!rr::stretch_deferrable(&c, &synth));
    }

    fn node_generator(kind: InstrumentKind, patcher: lynx_core::song::PatcherDoc) -> lynx_core::song::PatchNode {
        let mut n = lynx_core::song::PatchNode::default();
        n.generator = true;
        n.channel.instrument = kind;
        n.channel.patcher = patcher;
        n
    }

    fn node_effect(kind: EffectKind, patcher: lynx_core::song::PatcherDoc) -> lynx_core::song::PatchNode {
        let mut n = lynx_core::song::PatchNode::default();
        n.effect.kind = kind;
        n.effect.patcher = patcher;
        n
    }

    #[test]
    fn hosts_plugins_finds_a_hosted_plugin_at_any_depth() {
        use lynx_core::song::PatcherDoc;
        assert!(!rr::hosts_plugins(&PatcherDoc::default()));
        // a hosted plugin generator, directly
        let mut doc = PatcherDoc::default();
        doc.nodes.push(node_generator(InstrumentKind::Plugin, PatcherDoc::default()));
        assert!(rr::hosts_plugins(&doc));
        // a sampler generator holding nothing: no
        let mut doc = PatcherDoc::default();
        doc.nodes.push(node_generator(InstrumentKind::Sampler, PatcherDoc::default()));
        assert!(!rr::hosts_plugins(&doc));
        // an effect plugin nested inside a generator Patcher, inside an effect Patcher
        let mut inner = PatcherDoc::default();
        inner.nodes.push(node_effect(EffectKind::Plugin, PatcherDoc::default()));
        let mut mid = PatcherDoc::default();
        mid.nodes.push(node_effect(EffectKind::Patcher, inner));
        let mut doc = PatcherDoc::default();
        doc.nodes.push(node_generator(InstrumentKind::Patcher, mid));
        assert!(rr::hosts_plugins(&doc));
        // the same nesting with plain effects inside: no
        let mut inner = PatcherDoc::default();
        inner.nodes.push(node_effect(EffectKind::Compressor, PatcherDoc::default()));
        let mut doc = PatcherDoc::default();
        doc.nodes.push(node_effect(EffectKind::Patcher, inner));
        assert!(!rr::hosts_plugins(&doc));
    }

    #[test]
    fn rebuilds_inside_asks_the_factory_about_each_hosted_plugin() {
        use lynx_core::song::PatcherDoc;
        let mut doc = PatcherDoc::default();
        let mut node = node_generator(InstrumentKind::Plugin, PatcherDoc::default());
        node.channel.plugin.name = "VST3: Synth".into();
        doc.nodes.push(node);
        // no factory: nothing rebuilds, as in the C++
        assert!(!rr::rebuilds_inside(&doc, None));
        // a factory that refuses this plugin: no
        assert!(!rr::rebuilds_inside(&doc, Some(&|_| false)));
        // a factory that accepts it: yes; a factory keyed on the name sees the nested one too
        assert!(rr::rebuilds_inside(&doc, Some(&|_| true)));
        let by_name = |p: &lynx_core::song::PluginRef| p.name == "VST3: Synth";
        assert!(rr::rebuilds_inside(&doc, Some(&by_name)));
        let mut inner = PatcherDoc::default();
        let mut fx = node_effect(EffectKind::Plugin, PatcherDoc::default());
        fx.effect.plugin.name = "VST3: Synth".into();
        inner.nodes.push(fx);
        let mut outer = PatcherDoc::default();
        outer.nodes.push(node_effect(EffectKind::Patcher, inner));
        assert!(rr::rebuilds_inside(&outer, Some(&by_name)));
        assert!(!rr::rebuilds_inside(&outer, Some(&|p: &lynx_core::song::PluginRef| p.name == "other")));
        // a plugin-kind node the factory does not rebuild, over a plain effect: no
        let mut plain = PatcherDoc::default();
        plain.nodes.push(node_effect(EffectKind::Compressor, PatcherDoc::default()));
        assert!(!rr::rebuilds_inside(&plain, Some(&|_| true)));
    }

    #[test]
    fn meter_power_only_counts_what_a_reader_wants() {
        use lynx_core::meters::MeterBank;
        use std::sync::atomic::Ordering;
        let l = [1.0f32, 2.0, 3.0, 4.0];
        let r = [0.5f32, 0.5, 0.5, 0.5];
        let bank = MeterBank::default();
        // no reader: nothing is accumulated (and no bank at all is fine)
        rr::meter_power(None, 1, &l, &r, 4);
        rr::meter_power(Some(&bank), 1, &l, &r, 4);
        assert_eq!(bank.take_session_power(1), None);
        assert_eq!(bank.take_correlation_sums(1), (0.0, 0.0, 0.0));
        // power wanted: squaresOf each side over the frames
        bank.power_wanted.store(true, Ordering::Relaxed);
        rr::meter_power(Some(&bank), 1, &l, &r, 4);
        assert_eq!(bank.take_session_power(1), Some(((1.0 + 4.0 + 9.0 + 16.0) / 4.0, (0.25 + 0.25 + 0.25 + 0.25) / 4.0)));
        // correlation wanted: products and both squares, only the first n samples
        bank.correlation_wanted.store(true, Ordering::Relaxed);
        rr::meter_power(Some(&bank), 1, &l, &r, 2);
        assert_eq!(bank.take_correlation_sums(1), (1.5, 5.0, 0.5));
        // an out-of-range track accumulates nowhere
        rr::meter_power(Some(&bank), 9999, &l, &r, 4);
        assert_eq!(bank.take_session_power(9999), None);
        assert_eq!(bank.take_correlation_sums(9999), (0.0, 0.0, 0.0));
    }

    #[test]
    fn polyedit_state_key_is_empty_or_the_fnv_hex() {
        assert_eq!(rr::polyedit_state_key(&[]), "");
        // PolyEdit.cpp fnv: h = 1469598103934665603; h = (h ^ c) * 1099511628211
        let mut h: u64 = 1469598103934665603;
        for &c in &[1u8, 2, 3] {
            h = (h ^ c as u64).wrapping_mul(1099511628211);
        }
        assert_eq!(rr::polyedit_state_key(&[1, 2, 3]), format!("pe{h:016x}"));
        assert_ne!(rr::polyedit_state_key(&[1, 2, 3]), rr::polyedit_state_key(&[1, 2, 4]));
    }
}
