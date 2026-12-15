//! FL's "Create DirectWave instrument..." (the channel menu, form TDWPRenderForm): a sampling robot
//! that plays a channel's instrument key by key and velocity by velocity, records each note and
//! makes a multisampled sampler channel of the takes. Port of the pure part of
//! `core/AutoSampler.{h,cpp}` — the plan of the notes, the song that plays them, cutting the render
//! into takes and the sampler zones; the UI renders it with the export engine off the audio thread.
//! `float32` and `master_effects` are options for the caller (file writing, the export engine):
//! this module, like the C++, does not act on them.

use lynx_core::song::pattern::Pattern;
use lynx_core::song::project::PlayMode;
use lynx_core::song::{ChannelDef, InstrumentKind, Note, SampleZone, Song, PPQ, TICKS_PER_STEP};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub low_key: i32,
    pub high_key: i32,
    pub keys_per_zone: i32,
    /// the key played (the zone's root) sits this far above the zone's lowest key
    pub root_offset: i32,
    pub velocity_layers: i32,
    pub max_velocity: i32,
    /// how long each note is held ("Release after")
    pub hold_seconds: f64,
    /// after the release, the longest a take records ("Max length")
    pub max_seconds: f64,
    /// FL's "Stop on: Silence" (else "Max length": every take is hold + max long)
    pub stop_on_silence: bool,
    /// 0 stereo, 1 mono (merged), 2 mono (left only), 3 mono (right only)
    pub channels: i32,
    /// 32-bit float samples (else 16-bit int)
    pub float32: bool,
    pub declick_in: bool,
    pub declick_out: bool,
    /// one gain for every take, so the velocity layers keep their levels
    pub normalize: bool,
    pub insert_effects: bool,
    pub master_effects: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            low_key: 36,
            high_key: 83,
            keys_per_zone: 4,
            root_offset: 2,
            velocity_layers: 1,
            max_velocity: 127,
            hold_seconds: 2.0,
            max_seconds: 4.0,
            stop_on_silence: true,
            channels: 0,
            float32: false,
            declick_in: false,
            declick_out: true,
            normalize: false,
            insert_effects: false,
            master_effects: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Take {
    /// what is played (MIDI 0..127)
    pub key: i32,
    pub velocity: i32,
    /// the zone
    pub low_key: i32,
    pub high_key: i32,
    pub low_velocity: i32,
    pub high_velocity: i32,
    pub start_tick: i64,
}

impl Default for Take {
    fn default() -> Self {
        Self { key: 60, velocity: 100, low_key: 60, high_key: 60, low_velocity: 0, high_velocity: 127, start_tick: 0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub takes: Vec<Take>,
    /// the time each take gets in the render
    pub slot_ticks: i64,
    /// the note's length
    pub hold_ticks: i64,
    pub bpm: f64,
}

impl Default for Plan {
    fn default() -> Self {
        Self { takes: Vec::new(), slot_ticks: 0, hold_ticks: 0, bpm: 120.0 }
    }
}

/// One take's samples, cut from the render (`right` empty for mono).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cut {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

fn seconds_to_ticks(seconds: f64, bpm: f64) -> i64 {
    (seconds * bpm / 60.0 * PPQ as f64).ceil() as i64
}

fn ticks_to_seconds(ticks: i64, bpm: f64) -> f64 {
    ticks as f64 / PPQ as f64 * 60.0 / bpm.max(1.0)
}

/// The options in range (keys 0..127, low <= high, 1..128 keys per zone, 1..16 layers, velocity 1..127, 0.05..60 s).
pub fn clamped(mut o: Options) -> Options {
    o.low_key = o.low_key.clamp(0, 127);
    o.high_key = o.high_key.clamp(o.low_key, 127);
    o.keys_per_zone = o.keys_per_zone.clamp(1, 128);
    o.root_offset = o.root_offset.clamp(0, o.keys_per_zone - 1);
    o.velocity_layers = o.velocity_layers.clamp(1, 16);
    o.max_velocity = o.max_velocity.clamp(1, 127);
    o.hold_seconds = o.hold_seconds.clamp(0.05, 60.0);
    o.max_seconds = o.max_seconds.clamp(0.05, 60.0);
    o.channels = o.channels.clamp(0, 3);
    o
}

/// The takes, in key order then velocity order, at `bpm` (the render plays at the song's tempo).
pub fn plan(options: &Options, bpm: f64) -> Plan {
    let o = clamped(*options);
    let mut p = Plan::default();
    p.bpm = bpm.max(10.0);
    p.hold_ticks = seconds_to_ticks(o.hold_seconds, p.bpm).max(1);
    // every take gets hold + max length, rounded up to a step (FL lets the release ring up to "Max length")
    let slot = seconds_to_ticks(o.hold_seconds + o.max_seconds, p.bpm);
    p.slot_ticks = (((slot + TICKS_PER_STEP - 1) / TICKS_PER_STEP) * TICKS_PER_STEP).max(TICKS_PER_STEP);

    let mut at: i64 = 0;
    let mut low = o.low_key;
    while low <= o.high_key {
        let high = (low + o.keys_per_zone - 1).min(o.high_key);
        let root = (low + o.root_offset).min(high);
        let mut previous = 0;
        for layer in 0..o.velocity_layers {
            let velocity = ((o.max_velocity as f64 * (layer + 1) as f64 / o.velocity_layers as f64).round() as i32).max(1);
            let high_velocity = if layer == o.velocity_layers - 1 { 127 } else { velocity };
            p.takes.push(Take {
                key: root,
                low_key: low,
                high_key: high,
                velocity,
                low_velocity: if layer == 0 { 0 } else { previous + 1 },
                high_velocity,
                start_tick: at,
            });
            previous = high_velocity;
            at += p.slot_ticks;
        }
        low += o.keys_per_zone;
    }
    p
}

/// Seconds the render lasts.
pub fn render_seconds(plan: &Plan) -> f64 {
    ticks_to_seconds(plan.slot_ticks * plan.takes.len() as i64, plan.bpm)
}

/// The song that plays the takes: only `channel` (at 0 dB, centred, its loops / arpeggio as they
/// are), a pattern with one note per take; the mixer insert effects only when asked.
pub fn make_render_song(song: &Song, channel: i32, plan: &Plan, options: &Options) -> Song {
    let mut out = song.clone();
    if channel < 0 || channel as usize >= out.channels.len() {
        return out;
    }
    out.bpm = plan.bpm;
    for c in out.channels.iter_mut() {
        c.muted = true;
    }
    let source = &mut out.channels[channel as usize];
    source.muted = false;
    source.volume = 1.0; // channelGain (1) = 0 dB: the takes keep the instrument's own level
    source.pan = 0.0;
    if !options.insert_effects {
        source.mixer_track = 0;
    }
    // the automation and the controllers would move the instrument while it is sampled
    out.automations.clear();
    out.midi_links.clear();
    out.initial_values.clear();
    for p in out.patterns.iter_mut() {
        p.events.clear();
    }

    let mut p = Pattern::default();
    p.name = "Auto-sampler".to_string();
    for t in &plan.takes {
        p.notes.push(Note {
            start: t.start_tick,
            length: plan.hold_ticks,
            channel,
            key: t.key,
            velocity: t.velocity as f32 / 127.0,
            ..Default::default()
        });
    }
    p.length_ticks = (plan.slot_ticks * plan.takes.len() as i64).max(TICKS_PER_STEP);
    out.patterns.push(p);
    out.current_pattern = out.patterns.len() as i32 - 1;
    out.mode = PlayMode::Pattern;
    out.swing = 0.0;
    out
}

fn ramp(v: &mut [f32], declick_in: bool, declick_out: bool, fade_in: i32, fade_out: i32, peak: &mut f32) {
    let n = v.len() as i32;
    if declick_in {
        for i in 0..fade_in.min(n) {
            v[i as usize] *= i as f32 / fade_in as f32;
        }
    }
    if declick_out {
        for i in 0..fade_out.min(n) {
            let idx = (n - 1 - i) as usize;
            v[idx] *= i as f32 / fade_out as f32;
        }
    }
    for x in v.iter() {
        *peak = peak.max(x.abs());
    }
}

/// Cuts the render (`frames` long at `sample_rate`) into the takes: from each note's start to the
/// end of its sound (silence below −90 dBFS for 50 ms, or the slot's end) or hold + max length;
/// declick, mono and normalize as asked. `right` is the left channel again when `None`.
pub fn cut_takes(left: &[f32], right: Option<&[f32]>, frames: i32, sample_rate: f64, plan: &Plan, options: &Options) -> Vec<Cut> {
    let o = clamped(*options);
    if left.is_empty() || frames <= 0 || sample_rate <= 0.0 {
        return Vec::new();
    }
    let frames = frames.min(left.len() as i32);
    let right: &[f32] = match right {
        Some(r) => &r[..r.len().min(frames as usize)],
        None => &left[..frames as usize],
    };
    let frames = frames.min(right.len() as i32);
    let left = &left[..frames as usize];
    let to_frame = |tick: i64| (ticks_to_seconds(tick, plan.bpm) * sample_rate).round().clamp(0.0, frames as f64) as i32;
    const SILENCE: f32 = 3.1623e-5; // −90 dBFS
    let tail = (0.05 * sample_rate).round() as i32;
    let fade_in = ((0.002 * sample_rate).round() as i32).max(1);
    let fade_out = ((0.010 * sample_rate).round() as i32).max(1);

    let mut cuts: Vec<Cut> = Vec::new();
    let mut peak: f32 = 0.0;
    for t in &plan.takes {
        let start = to_frame(t.start_tick);
        let slot_end = to_frame(t.start_tick + plan.slot_ticks);
        let end = if o.stop_on_silence {
            let mut last = start;
            for i in start..slot_end {
                if left[i as usize].abs() > SILENCE || right[i as usize].abs() > SILENCE {
                    last = i + 1;
                }
            }
            slot_end.min(last + tail)
        } else {
            slot_end.min(to_frame(t.start_tick + seconds_to_ticks(o.hold_seconds + o.max_seconds, plan.bpm)))
        };
        let n = (end - start).max(1);

        let mut c = Cut::default();
        c.left = vec![0.0; n as usize];
        if o.channels == 0 {
            c.right = vec![0.0; n as usize];
        }
        for i in 0..n {
            if start + i >= frames {
                break;
            }
            let (l, r) = (left[(start + i) as usize], right[(start + i) as usize]);
            match o.channels {
                0 => {
                    c.left[i as usize] = l;
                    c.right[i as usize] = r;
                }
                1 => c.left[i as usize] = 0.5 * (l + r),
                2 => c.left[i as usize] = l,
                _ => c.left[i as usize] = r,
            }
        }
        ramp(&mut c.left, o.declick_in, o.declick_out, fade_in, fade_out, &mut peak);
        if !c.right.is_empty() {
            ramp(&mut c.right, o.declick_in, o.declick_out, fade_in, fade_out, &mut peak);
        }
        cuts.push(c);
    }

    if o.normalize && peak > SILENCE {
        let gain = 1.0 / peak; // one gain for every take: the velocity layers keep their levels
        for c in cuts.iter_mut() {
            for x in c.left.iter_mut() {
                *x *= gain;
            }
            for x in c.right.iter_mut() {
                *x *= gain;
            }
        }
    }
    cuts
}

/// The sampler zones of the takes (paths[i] = the file of take i).
pub fn zones(plan: &Plan, paths: &[String]) -> Vec<SampleZone> {
    let mut out = Vec::new();
    for (i, t) in plan.takes.iter().enumerate() {
        if i >= paths.len() {
            break;
        }
        out.push(SampleZone {
            path: paths[i].clone(),
            root_key: t.key,
            low_key: t.low_key,
            high_key: t.high_key,
            low_velocity: t.low_velocity,
            high_velocity: t.high_velocity,
            ..Default::default()
        });
    }
    out
}

/// The sampler channel that plays them: the source channel's name + " (sampled)", its volume
/// and pan, and its mixer insert unless the takes already went through the insert's effects;
/// notes fade out over a short release after their end.
pub fn make_sampler_channel(source: &ChannelDef, zone_list: Vec<SampleZone>, options: &Options) -> ChannelDef {
    let mut c = ChannelDef::default();
    c.name = format!("{} (sampled)", source.name);
    c.instrument = InstrumentKind::Sampler;
    c.volume = source.volume;
    c.pan = source.pan;
    c.colour = source.colour;
    c.group = source.group;
    c.mixer_track = if options.insert_effects { 0 } else { source.mixer_track };
    c.sample_path = zone_list.first().map(|z| z.path.clone()).unwrap_or_default();
    c.zones = zone_list;
    c.sampler.release = 0.25; // the take holds the note and its release; a shorter note fades out
    c
}

/// A file name for a take: "<base> <key name><octave> v<velocity>" (keys as FL names them, C5 = 60).
pub fn take_file_name(base: &str, take: &Take) -> String {
    let mut clean: String = base
        .chars()
        .map(|ch| if "<>:\"/\\|?*".contains(ch) || (ch as u32) < 32 { '_' } else { ch })
        .collect();
    while clean.ends_with(' ') || clean.ends_with('.') {
        clean.pop();
    }
    if clean.is_empty() {
        clean = "Sample".to_string();
    }
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let key = take.key.clamp(0, 127);
    format!("{} {}{} v{}.wav", clean, NAMES[(key % 12) as usize], key / 12, take.velocity)
}

#[cfg(test)]
mod tests {
    use super::*;

    // C++ `tests/Rack165Tests.inc` rack165_autosampler_plan
    #[test]
    fn autosampler_plan_defaults() {
        let o = Options::default(); // 36..83, 4 keys per zone, root offset 2, 1 layer
        let p = plan(&o, 120.0);
        assert_eq!(p.takes.len(), 12);
        assert_eq!((p.takes[0].key, p.takes[0].low_key, p.takes[0].high_key, p.takes[0].velocity), (38, 36, 39, 127));
        assert_eq!((p.takes[11].low_key, p.takes[11].high_key, p.takes[11].low_velocity, p.takes[11].high_velocity), (80, 83, 0, 127));
        assert_eq!(p.hold_ticks, 2 * 2 * PPQ); // 2 s at 120 BPM = 4 beats
        assert_eq!(p.slot_ticks, 6 * 2 * PPQ); // hold + max = 6 s
        assert_eq!(p.takes[1].start_tick, p.slot_ticks);
        assert!((render_seconds(&p) - 72.0).abs() < 1e-9);

        let mut o = Options { velocity_layers: 2, low_key: 60, high_key: 62, keys_per_zone: 2, root_offset: 5, ..Default::default() };
        // rootOffset 5 is clamped into the zone
        let mut p2 = plan(&o, 120.0);
        assert_eq!(p2.takes.len(), 4);
        assert_eq!((p2.takes[0].velocity, p2.takes[0].low_velocity, p2.takes[0].high_velocity), (64, 0, 64));
        assert_eq!((p2.takes[1].velocity, p2.takes[1].low_velocity, p2.takes[1].high_velocity), (127, 65, 127));
        assert_eq!((p2.takes[0].key, p2.takes[2].low_key, p2.takes[2].high_key, p2.takes[2].key), (61, 62, 62, 62));
        assert_eq!(take_file_name("Pad: 1", &p2.takes[0]), "Pad_ 1 C#5 v64.wav");

        let zs = zones(&p2, &["a".to_string(), "b".to_string(), "c".to_string(), "d".to_string()]);
        assert_eq!(zs.len(), 4);
        assert_eq!((zs[1].path.as_str(), zs[1].root_key, zs[1].low_velocity), ("b", 61, 65));
        o.root_offset = 0;
        p2 = plan(&o, 120.0);
        assert_eq!(p2.takes[0].key, 60);
    }

    // C++ `tests/Rack165Tests.inc` rack165_autosampler_render_song_and_cuts
    #[test]
    fn autosampler_render_song_and_cuts() {
        let mut song = Song::default();
        song.bpm = 120.0;
        for _ in 0..3 {
            song.channels.push(ChannelDef::default());
        }
        song.channels[1].volume = 0.5;
        song.channels[1].pan = 0.4;
        song.channels[1].mixer_track = 3;
        song.channels[1].name = "Lead".to_string();
        song.patterns = vec![Pattern::default()];
        let mut o = Options { low_key: 60, high_key: 67, hold_seconds: 0.5, max_seconds: 0.5, ..Default::default() };
        let p = plan(&o, song.bpm);
        assert_eq!(p.takes.len(), 2);
        let r = make_render_song(&song, 1, &p, &o);
        assert!(r.channels[0].muted && r.channels[2].muted && !r.channels[1].muted);
        assert_eq!((r.channels[1].volume, r.channels[1].pan, r.channels[1].mixer_track), (1.0, 0.0, 0));
        assert_eq!((r.current_pattern, r.mode, r.patterns[1].notes.len()), (1, PlayMode::Pattern, 2));
        assert_eq!((r.patterns[1].notes[1].start, r.patterns[1].notes[1].key, r.patterns[1].length_ticks), (p.slot_ticks, 66, 2 * p.slot_ticks));

        // a render: take 1 rings 0.2 s, take 2 0.6 s (at 1 kHz)
        let rate = 1000.0;
        let slot = (p.slot_ticks as f64 / PPQ as f64 * 60.0 / 120.0 * rate).round() as usize;
        let mut left = vec![0.0f32; 2 * slot];
        let mut right = vec![0.0f32; 2 * slot];
        for i in 0..200 {
            left[i] = 0.25;
        }
        for i in 0..600 {
            right[slot + i] = -0.5;
        }
        let mut cuts = cut_takes(&left, Some(&right), left.len() as i32, rate, &p, &o);
        assert_eq!(cuts.len(), 2);
        assert_eq!((cuts[0].left.len(), cuts[0].right.len()), (250, 250)); // + 50 ms of tail
        assert_eq!(cuts[1].left.len(), 650);
        assert_eq!(*cuts[0].left.last().unwrap(), 0.0); // declicked out

        o.normalize = true;
        o.channels = 1; // mono merged
        o.declick_out = false;
        cuts = cut_takes(&left, Some(&right), left.len() as i32, rate, &p, &o);
        assert!(cuts[0].right.is_empty() && (cuts[1].left[10] + 1.0).abs() < 1e-6 && (cuts[0].left[10] - 0.5).abs() < 1e-6);

        o.stop_on_silence = false;
        cuts = cut_takes(&left, Some(&right), left.len() as i32, rate, &p, &o);
        assert_eq!(cuts[0].left.len(), slot);

        let c = make_sampler_channel(&song.channels[1], zones(&p, &["x.wav".to_string(), "y.wav".to_string()]), &o);
        // o.channels == 1 and insertEffects off, so the insert follows the source (C++: mixerTrack 3)
        assert_eq!((c.name.as_str(), c.instrument, c.zones.len(), c.mixer_track), ("Lead (sampled)", InstrumentKind::Sampler, 2, 3));
        assert_eq!((c.volume, c.pan, c.sample_path.as_str(), c.sampler.release), (0.5, 0.4, "x.wav", 0.25));
    }

    #[test]
    fn autosampler_clamped_and_edges() {
        let o = clamped(Options { low_key: -5, high_key: 999, keys_per_zone: 0, root_offset: 99, velocity_layers: 99, max_velocity: 0, hold_seconds: 0.0, max_seconds: 99.0, channels: 9, ..Default::default() });
        assert_eq!((o.low_key, o.high_key, o.keys_per_zone, o.root_offset, o.velocity_layers, o.max_velocity), (0, 127, 1, 0, 16, 1));
        assert_eq!((o.hold_seconds, o.max_seconds, o.channels), (0.05, 60.0, 3));
        // low > high after clamping low: high follows low
        assert_eq!(clamped(Options { low_key: 100, high_key: 10, ..Default::default() }).high_key, 100);
        // no bpm below 10 in a plan; empty buffer / bad rate cut nothing
        assert_eq!(plan(&Options::default(), 1.0).bpm, 10.0);
        let p = plan(&Options::default(), 120.0);
        assert!(cut_takes(&[], None, 0, 44100.0, &p, &Options::default()).is_empty());
        assert!(cut_takes(&[0.0], None, 1, 0.0, &p, &Options::default()).is_empty());
        // out-of-range channel: the song comes back unchanged (tempo included)
        let mut song = Song::default();
        song.bpm = 99.0;
        let r = make_render_song(&song, 0, &p, &Options::default());
        assert_eq!(r.bpm, 99.0);
        // mono left / right selection, declick-in ramp
        let left = vec![1.0f32; 48000];
        let right = vec![-1.0f32; 48000];
        let mut o2 = Options { low_key: 60, high_key: 60, hold_seconds: 0.05, max_seconds: 0.05, declick_in: true, declick_out: false, ..Default::default() };
        let p2 = plan(&o2, 120.0);
        o2.channels = 2;
        let cuts = cut_takes(&left, Some(&right), left.len() as i32, 48000.0, &p2, &o2);
        assert_eq!(cuts[0].left[0], 0.0); // fade-in starts at 0
        assert!(cuts[0].left[1] > 0.0 && cuts[0].left[1] < 0.02);
        o2.channels = 3;
        let cuts = cut_takes(&left, Some(&right), left.len() as i32, 48000.0, &p2, &o2);
        assert!((cuts[0].left[100] + 1.0).abs() < 1e-6); // right only, past the fade
        // file names: replaced characters, trailing space/dot trimmed, empty base
        assert_eq!(take_file_name("", &Take::default()), "Sample C5 v100.wav");
        assert_eq!(take_file_name("a/b.. ", &Take { key: 69, velocity: 5, ..Default::default() }), "a_b A5 v5.wav");
        assert_eq!(take_file_name("x", &Take { key: 200, velocity: 1, ..Default::default() }), "x G10 v1.wav");
        // zones stop at the shorter list
        assert_eq!(zones(&p, &["only".to_string()]).len(), 1);
    }

    #[test]
    fn autosampler_more_cpp_edges() {
        // seconds <-> ticks: ceil, and a bpm floor of 1 when converting back
        assert_eq!(seconds_to_ticks(0.0, 120.0), 0);
        assert_eq!(seconds_to_ticks(1.0, 120.0), 2 * PPQ);
        assert_eq!(seconds_to_ticks(0.001, 120.0), (0.001 * 120.0 / 60.0 * PPQ as f64).ceil() as i64);
        assert!((ticks_to_seconds(2 * PPQ, 120.0) - 1.0).abs() < 1e-12);
        assert_eq!(ticks_to_seconds(PPQ, 0.0), 60.0);

        // the last zone is cut at high_key; the root stays inside it
        let p = plan(&Options::default(), 120.0);
        assert_eq!((p.takes[11].key, p.takes[11].low_key, p.takes[11].high_key), (82, 80, 83));
        // one zone wider than the range: root offset clamps to the zone's keys
        let p = plan(&Options { low_key: 60, high_key: 61, keys_per_zone: 4, root_offset: 3, ..Default::default() }, 120.0);
        assert_eq!(p.takes.len(), 1);
        assert_eq!((p.takes[0].key, p.takes[0].low_key, p.takes[0].high_key), (61, 60, 61));

        // velocity layers round and split [0, 127] with no gap
        let p = plan(&Options { low_key: 60, high_key: 60, velocity_layers: 3, max_velocity: 100, ..Default::default() }, 120.0);
        let v: Vec<_> = p.takes.iter().map(|t| (t.velocity, t.low_velocity, t.high_velocity)).collect();
        assert_eq!(v, [(33, 0, 33), (67, 34, 67), (100, 68, 127)]);

        // declick ramps: 2 ms in, 10 ms out at 1 kHz
        let left = vec![1.0f32; 10000];
        let o = Options { low_key: 60, high_key: 60, hold_seconds: 0.05, max_seconds: 0.05, stop_on_silence: false, declick_in: true, ..Default::default() };
        let p = plan(&o, 120.0);
        let c = &cut_takes(&left, None, left.len() as i32, 1000.0, &p, &o)[0].left;
        assert_eq!((c[0], c[1], c[2], c[3]), (0.0, 0.5, 1.0, 1.0));
        let n = c.len();
        assert_eq!((c[n - 1], c[n - 2], c[n - 11], c[n - 12]), (0.0, 0.1, 1.0, 1.0));

        // mono merge, and a right channel shorter than the left bounds the render
        let o = Options { low_key: 60, high_key: 60, hold_seconds: 0.05, max_seconds: 0.05, channels: 1, declick_out: false, ..Default::default() };
        let p = plan(&o, 120.0);
        let c = cut_takes(&[1.0], Some(&[3.0]), 1, 1000.0, &p, &o);
        assert_eq!(c[0].left[0], 2.0);
        assert!(c[0].right.is_empty());
        let short = cut_takes(&left, Some(&[0.0; 10]), left.len() as i32, 1000.0, &p, &o);
        assert!(short[0].left.len() <= 10);
        // no right channel: the left is used for both
        let c = cut_takes(&left, None, left.len() as i32, 1000.0, &p, &o);
        assert_eq!(c[0].left[0], 1.0);

        // more paths than takes: only one zone per take
        assert_eq!(zones(&p, &["a".to_string(), "b".to_string(), "c".to_string()]).len(), 1);

        // sampler channel: the insert is kept only when the takes were dry; empty zones
        let src = ChannelDef { name: "S".into(), volume: 0.3, pan: -0.2, colour: 7, group: 4, mixer_track: 5, ..Default::default() };
        let c = make_sampler_channel(&src, Vec::new(), &Options { insert_effects: true, ..Default::default() });
        assert_eq!((c.mixer_track, c.sample_path.as_str(), c.zones.len()), (0, "", 0));
        assert_eq!((c.volume, c.pan, c.colour, c.group), (0.3, -0.2, 7, 4));
        let c = make_sampler_channel(&src, zones(&p, &["x".to_string()]), &Options::default());
        assert_eq!((c.mixer_track, c.sample_path.as_str()), (5, "x"));

        // file names: keys clamp to 0..127; a base of only separators is kept as underscores
        assert_eq!(take_file_name("x", &Take { key: -1, ..Default::default() }), "x C0 v100.wav");
        assert_eq!(take_file_name("x", &Take { key: 127, ..Default::default() }), "x G10 v100.wav");
        assert_eq!(take_file_name("a\u{1}b", &Take::default()), "a_b C5 v100.wav");
        assert_eq!(take_file_name("///", &Take::default()), "___ C5 v100.wav");
    }
}
