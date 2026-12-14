//! Port of `src/core/FruitySlicer.{h,cpp}`: FL's Fruity Slicer state (its 0xD5
//! stream, read and written byte for byte), the slice edits FL makes to the
//! sample when it loads (reverse, declick, stretch, fades) and what a note plays.

use std::f64::consts::PI;

use lynx_core::song::ChannelDef;

use crate::sample::SampleData;

/// One slice of a Fruity Slicer state.
#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    pub name: String,
    /// first frame of the slice in the sample
    pub position: i32,
    /// the slice's own key (`SliceKeyMenu`); −1 = the first note + its index
    pub key: i32,
    /// its place in beats when it came with one (a .zgr groove); −1 = from its position
    pub beat: f32,
    /// bit 0: reversed ("REV")
    pub flags: u8,
}

impl Default for Slice {
    fn default() -> Self {
        Self { name: String::new(), position: 0, key: -1, beat: -1.0, flags: 0 }
    }
}

impl Slice {
    pub fn reversed(&self) -> bool {
        self.flags & 1 != 0
    }
}

/// FL's saved Fruity Slicer state.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub version: u32,
    /// "BEATS" (original sample length)
    pub length_beats: f32,
    /// "BPM" (original sample tempo)
    pub bpm: f32,
    /// PS wheel, −1200…1200
    pub pitch_cents: i32,
    /// TS wheel, −20000…20000: length factor `2^(v/10000)`
    pub stretch: i32,
    /// stretch method (0 Fill gaps, 1 Alt fill gaps, 2…7 the licensed engine's modes)
    pub method: i32,
    /// ATT wheel, 0…100 ms
    pub fade_in_ms: i32,
    /// DEC wheel, 0…100 ms
    pub fade_out_ms: i32,
    pub path: String,
    pub slices: Vec<Slice>,
    /// "ANIMATE" (P+0x141)
    pub animate: u8,
    /// the note of slice 1
    pub first_note: i32,
    /// "PLAY TO END": a slice plays on to the sample's end
    pub play_to_end: u8,
    /// the sample's rate when saved
    pub sample_rate: i32,
    /// "AUTO-DUMP"
    pub auto_dump: u8,
    /// "DECLICK"
    pub declick: u8,
    /// "AUTO-FIT"
    pub auto_fit: u8,
    /// the editor's display mode
    pub display: i32,
    /// v16: FL's 364-byte voice settings block, kept as saved
    pub voice_block: Vec<u8>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: 16,
            length_beats: 4.0,
            bpm: 140.0,
            pitch_cents: 0,
            stretch: 0,
            method: 0,
            fade_in_ms: 0,
            fade_out_ms: 0,
            path: String::new(),
            slices: Vec::new(),
            animate: 0,
            first_note: 60,
            play_to_end: 0,
            sample_rate: 44100,
            auto_dump: 1,
            declick: 0,
            auto_fit: 1,
            display: 0,
            voice_block: Vec::new(),
        }
    }
}

struct Reader<'a> {
    d: &'a [u8],
    pos: usize,
    ok: bool,
}

impl<'a> Reader<'a> {
    fn new(d: &'a [u8]) -> Self {
        Self { d, pos: 0, ok: true }
    }

    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        if self.pos + N > self.d.len() {
            self.ok = false;
            return [0; N];
        }
        let mut v = [0u8; N];
        v.copy_from_slice(&self.d[self.pos..self.pos + N]);
        self.pos += N;
        v
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes())
    }
    fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.bytes())
    }
    fn f32(&mut self) -> f32 {
        f32::from_le_bytes(self.bytes())
    }
    fn u8(&mut self) -> u8 {
        self.bytes::<1>()[0]
    }

    fn str8(&mut self) -> String {
        let n = self.u8() as usize;
        if !self.ok || self.pos + n > self.d.len() {
            self.ok = false;
            return String::new();
        }
        let s = String::from_utf8_lossy(&self.d[self.pos..self.pos + n]).into_owned();
        self.pos += n;
        s
    }
}

/// FL's 0xD5 state (versions 13…16; `FUN_00766c40`). `None` when it is not a
/// Fruity Slicer state LYNX can read.
pub fn parse(bytes: &[u8]) -> Option<State> {
    let mut r = Reader::new(bytes);
    let mut s = State { version: r.u32(), ..State::default() };
    if !r.ok || s.version < 13 || s.version > 16 {
        return None;
    }
    s.length_beats = r.f32();
    s.bpm = r.f32();
    s.pitch_cents = r.i32();
    s.stretch = r.i32();
    s.method = r.i32();
    if s.version < 15 && s.method > 1 {
        s.method += 2;
    }
    s.fade_in_ms = r.i32();
    s.fade_out_ms = r.i32();
    s.path = r.str8();
    let count = r.u32();
    if !r.ok || count > 4096 {
        return None;
    }
    for _ in 0..count {
        if !r.ok {
            break;
        }
        let slice = Slice { name: r.str8(), position: r.i32(), key: r.i32(), beat: r.f32(), flags: r.u8() };
        s.slices.push(slice);
    }
    s.animate = r.u8();
    s.first_note = r.i32();
    s.play_to_end = r.u8();
    s.sample_rate = r.i32();
    s.auto_dump = r.u8();
    s.declick = r.u8();
    s.auto_fit = r.u8();
    if !r.ok {
        return None;
    }
    if s.version >= 14 {
        s.display = r.i32();
    }
    if !r.ok {
        return None;
    }
    if bytes.len() - r.pos >= 364 {
        s.voice_block = bytes[r.pos..r.pos + 364].to_vec();
    }
    s.first_note = s.first_note.clamp(0, 124);
    Some(s)
}

/// The state as FL writes it (version 16).
pub fn write(s: &State) -> Vec<u8> {
    let mut d = Vec::new();
    d.extend_from_slice(&16u32.to_le_bytes());
    d.extend_from_slice(&s.length_beats.to_le_bytes());
    d.extend_from_slice(&s.bpm.to_le_bytes());
    d.extend_from_slice(&s.pitch_cents.to_le_bytes());
    d.extend_from_slice(&s.stretch.to_le_bytes());
    d.extend_from_slice(&s.method.to_le_bytes());
    d.extend_from_slice(&s.fade_in_ms.to_le_bytes());
    d.extend_from_slice(&s.fade_out_ms.to_le_bytes());
    let path = &s.path.as_bytes()[..s.path.len().min(255)];
    d.push(path.len() as u8);
    d.extend_from_slice(path);
    d.extend_from_slice(&(s.slices.len() as u32).to_le_bytes());
    for slice in &s.slices {
        let name = &slice.name.as_bytes()[..slice.name.len().min(255)];
        d.push(name.len() as u8);
        d.extend_from_slice(name);
        d.extend_from_slice(&slice.position.to_le_bytes());
        d.extend_from_slice(&slice.key.to_le_bytes());
        d.extend_from_slice(&slice.beat.to_le_bytes());
        d.push(slice.flags);
    }
    d.push(s.animate);
    d.extend_from_slice(&s.first_note.to_le_bytes());
    d.push(s.play_to_end);
    d.extend_from_slice(&s.sample_rate.to_le_bytes());
    d.push(s.auto_dump);
    d.push(s.declick);
    d.push(s.auto_fit);
    d.extend_from_slice(&s.display.to_le_bytes());
    if s.voice_block.len() == 364 {
        d.extend_from_slice(&s.voice_block);
    }
    d
}

/// Slice i's length in frames, as FL computes it (`FUN_00769900`): up to the
/// next slice (at least 1), the last to the end.
pub fn slice_lengths(s: &State, frames: i64) -> Vec<i64> {
    s.slices
        .iter()
        .enumerate()
        .map(|(i, slice)| {
            if i + 1 < s.slices.len() {
                1.max(s.slices[i + 1].position as i64 - slice.position as i64)
            } else {
                frames - slice.position as i64
            }
        })
        .collect()
}

fn channels(d: &SampleData) -> usize {
    if d.right.is_empty() { 1 } else { 2 }
}

/// Reverses frames `first..=last` of every channel.
pub fn reverse_region(data: &mut SampleData, first: i64, last: i64) {
    let frames = data.left.len() as i64;
    let first = first.max(0);
    let last = last.min(frames - 1);
    if first >= last {
        return;
    }
    if first < 0 {
        return;
    }
    let (a, b) = (first as usize, last as usize);
    data.left[a..=b].reverse();
    if !data.right.is_empty() {
        data.right[a..=b].reverse();
    }
}

/// FL's two slice fades (`FUN_00607ed0` with `FUN_0076a830`): in = linear,
/// out = the "L11" curve; both a raised cosine when the faded part is 50 ms or less.
pub fn fade_region(data: &mut SampleData, first: i64, last: i64, fade_in: bool) {
    let frames = data.left.len() as i64;
    if frames <= 0 || last < first {
        return;
    }
    let ms = (last - first + 1) as f64 * 1000.0 / data.sample_rate;
    let cosine = ms <= 50.0;
    let (from, to) = if fade_in { (0.0, 1.0) } else { (1.0, 0.0) };
    let span = 1.0 / (last - first + 2) as f64;
    let ln11 = 11.0f64.ln();
    for k in first.max(0)..=last.min(frames - 1) {
        let mut t = (k - first + 1) as f64 * span;
        if cosine {
            t = ((1.0 - t) * PI).cos().mul_add(1.0, 1.0) * 0.5;
        } else if !fade_in {
            t = 1.0 - t;
            t = ((t as f32 as f64 * ln11).exp() - 1.0) as f32 as f64 * 0.1;
            t = 1.0 - t;
        }
        let gain = t * (to - from) + from;
        data.left[k as usize] = (data.left[k as usize] as f64 * gain) as f32;
        if !data.right.is_empty() {
            data.right[k as usize] = (data.right[k as usize] as f64 * gain) as f32;
        }
    }
}

/// FL's end declick (`FUN_00608530` → `FUN_0060d020` → `FUN_0060cdd0`): over
/// the last `0.04·0.7 s` of the slice (after its trailing zeros), a one-pole
/// low-pass whose rate climbs from `2/sr` to `22050·2/sr` is taken away, and
/// the last millisecond fades out on a raised cosine.
pub fn declick_end(data: &mut SampleData, first: i64, last: i64) {
    let frames = data.left.len() as i64;
    let last = last.min(frames - 1);
    let first = first.max(0);
    if frames <= 0 || last <= first {
        return;
    }
    let sr = data.sample_rate;
    let wanted = (sr * 0.04 * 0.7).round_ties_even() as i32;
    for c in 0..channels(data) {
        let x = if c == 0 { &mut data.left } else { &mut data.right };
        let mut end = last;
        let mut available = (last - first + 1) as i32;
        for i in 0..available {
            if x[(last - i as i64) as usize] != 0.0 {
                end = last - i as i64;
                available -= i;
                break;
            }
        }
        let n = wanted.min(available);
        if n <= 0 {
            continue;
        }
        let rate_step = 22050.0f64.ln() / n as f64;
        let fade_length = (sr * 0.001).round_ties_even().min(n as f64) as i32;
        let fade_from = n - fade_length;
        let mut low = 0.0f64;
        let mut fade = 1.0f64;
        let mut at = end - (n as i64 - 1);
        for i in 1..=n {
            let mut rate = (2.0 / sr) * (i as f64 * rate_step).exp();
            if rate >= 1.0 {
                rate = 1.0;
            }
            low += rate * (x[at as usize] as f64 - low);
            if i > fade_from {
                fade = (((i - fade_from) as f64 / (fade_length + 1) as f64 * PI).cos() + 1.0) * 0.5;
            }
            x[at as usize] = ((x[at as usize] as f64 - low) * fade) as f32;
            at += 1;
        }
    }
}

/// TS's length factor, FL's `Exp(Ln 2 · v / 10000)` in single precision.
pub fn stretch_factor(stretch: i32) -> f32 {
    (2.0f64.ln() * (stretch as f32 / 10000.0) as f64).exp() as f32
}

/// Where the slices start in the prepared sample (moved by a Fill gaps stretch).
pub fn played_starts(s: &State, frames: i64) -> Vec<i32> {
    let stretched = s.stretch != 0 && s.method < 2 && frames > 0;
    let factor = if stretched { stretch_factor(s.stretch) as f64 } else { 1.0 };
    s.slices
        .iter()
        .map(|slice| if stretched { (slice.position as f64 * factor).round_ties_even() as i32 } else { slice.position })
        .collect()
}

/// `FUN_0075b5d0` on one slice (16-bit values, interleaved): `from` (old
/// frames) grows into `to` (new frames).
pub fn fill_gaps(from: &[i16], to: &mut [i16], old_frames: i32, new_frames: i32, channels: i32, sample_rate: i32, method: i32) {
    let ch = channels.max(1) as usize;
    let old_n = old_frames.max(0) as usize * ch;
    let new_n = new_frames.max(0) as usize * ch;
    let mut src = vec![0.0f32; old_n];
    let mut dst = vec![0.0f32; new_n];
    for i in 0..old_n.min(from.len()) {
        src[i] = from[i] as f64 as f32 * 3.0517578125e-05;
    }
    let tail = ((sample_rate * 10 + 500) / 1000) as usize;
    let mut silent = true;
    let start = old_frames.max(0) as usize;
    let stop = start.saturating_sub(tail) * ch;
    for i in ((stop)..(start * ch)).rev() {
        if src[i] as f64 > 3.0517578125e-05 {
            silent = false;
            break;
        }
    }
    let store = |dst: &[f32], to: &mut [i16], count: usize| {
        for i in 0..count.min(to.len()) {
            let v = (dst[i] as f64 * 32768.0).round_ties_even();
            to[i] = v.clamp(-32768.0, 32767.0) as i16;
        }
    };
    if silent {
        let n = old_frames.min(new_frames).max(0) as usize * ch;
        dst[..n].copy_from_slice(&src[..n]);
        store(&dst, to, new_n);
        return;
    }
    let twice = old_frames * 2;
    for c in 0..ch {
        let at = |frame: i32| -> f32 {
            let i = frame as i64 * ch as i64 + c as i64;
            if i >= 0 && (i as usize) < src.len() { src[i as usize] } else { 0.0 }
        };
        let mut first = (old_frames + 1) >> 1;
        let mut last = old_frames - 1;
        let back = 1.max((sample_rate * 20 + 500) / 1000);
        let mut none = true;
        for k in (first - back).max(0)..=old_frames - 2 {
            if k >= 1 && at(k - 1).abs() < at(k).abs() && at(k + 1).abs() <= at(k).abs() {
                if none {
                    none = false;
                    first = k;
                }
                last = k;
            }
        }
        let span = 1.max(last - first);
        for k in 0..new_frames {
            let mut x;
            if k < first {
                x = at(k);
            } else {
                let idx = ((k - first) + span) % (span * 2);
                x = at((idx - span).abs() + first);
            }
            if k < twice {
                if old_frames <= k && old_frames < twice {
                    let t = (k - old_frames) as f32 / (twice - old_frames) as f32;
                    let mut g = (1.0 - t) * (1.0 - t) * (1.0 - t);
                    if method & 1 == 0 {
                        if 0.5 < t {
                            let u = 1.0 - (t - 0.5) * 2.0;
                            g += (0.275 - g) * (1.0 - u * u * u);
                        }
                    } else if 0.5 < t {
                        let u = 1.0 - (t - 0.5) * 2.0;
                        let w = (t - 0.5) * 2.0;
                        g = (g + (0.1375 - g) * (1.0 - u * u * u)) * (1.0 - w * w * w);
                    }
                    x *= g;
                }
            } else {
                x = 0.0;
            }
            dst[k as usize * ch + c] = x;
        }
    }
    if method & 1 == 0 {
        let end = twice.min(new_frames);
        let fade = ((sample_rate * 2 + 500) / 1000).min(end - 1).max(0);
        if fade > 0 {
            for c in 0..ch {
                for k in (end - fade)..end {
                    let d = (fade - 1) as f64;
                    let d = if d < 1.0 { 1.0 } else { d };
                    let r = ((k - (end - fade)) as f64 / d).clamp(0.0, 1.0);
                    dst[k as usize * ch + c] *= (1.0 - r) as f32;
                }
            }
        }
    }
    store(&dst, to, new_n);
}

/// FL's edits to the loaded sample, in FL's order (`FUN_007686d0`).
pub fn prepare(sample: &SampleData, s: &State) -> SampleData {
    let frames = sample.frames() as i64;
    let mut data = SampleData::new();
    data.sample_rate = sample.sample_rate;
    data.left.extend_from_slice(&sample.left_data()[..frames as usize]);
    if sample.is_stereo() {
        data.right.extend_from_slice(&sample.right_data()[..frames as usize]);
    }
    if frames <= 0 || s.slices.is_empty() {
        return data;
    }
    let lengths = slice_lengths(s, frames);
    let each = |f: &mut dyn FnMut(usize, i64, i64)| {
        for i in 0..s.slices.len() {
            if lengths[i] > 0 {
                f(i, s.slices[i].position as i64, lengths[i]);
            }
        }
    };
    each(&mut |i, start, length| {
        if s.slices[i].reversed() {
            reverse_region(&mut data, start, start + length - 1);
        }
    });
    if s.declick != 0 {
        each(&mut |_, start, length| declick_end(&mut data, start, start + length - 1));
    }
    if s.stretch != 0 && s.method < 2 {
        let factor = stretch_factor(s.stretch) as f64;
        let ch = channels(&data) as i32;
        let new_frames = (frames as f64 * factor).round_ties_even() as i64;
        let mut old = vec![0i16; frames as usize * ch as usize];
        let mut fresh = vec![0i16; new_frames.max(0) as usize * ch as usize];
        for i in 0..frames as usize {
            for c in 0..ch as usize {
                let v = (if c == 0 { data.left[i] } else { data.right[i] } as f64 * 32768.0).round_ties_even();
                old[i * ch as usize + c] = v.clamp(-32768.0, 32767.0) as i16;
            }
        }
        let starts = played_starts(s, frames);
        let sr = data.sample_rate.round_ties_even() as i32;
        for i in 0..s.slices.len() {
            let old_length = lengths[i] as i32;
            let new_length = if i + 1 < starts.len() {
                1.max(starts[i + 1] as i64 - starts[i] as i64) as i32
            } else {
                (new_frames - starts[i] as i64) as i32
            };
            let from = s.slices[i].position as i64;
            let to = starts[i] as i64;
            if old_length <= 0
                || new_length <= 0
                || from < 0
                || to < 0
                || from + old_length as i64 > frames
                || to + new_length as i64 > new_frames
            {
                continue;
            }
            let o = &old[from as usize * ch as usize..(from as usize + old_length as usize) * ch as usize];
            let t = &mut fresh[to as usize * ch as usize..(to as usize + new_length as usize) * ch as usize];
            if old_length < new_length {
                fill_gaps(o, t, old_length, new_length, ch, sr, if old_length < 150 { 0 } else { s.method });
            } else {
                let n = new_length as usize * ch as usize;
                t[..n].copy_from_slice(&o[..n]);
            }
        }
        data.left = vec![0.0; new_frames.max(0) as usize];
        if ch == 2 {
            data.right = vec![0.0; new_frames.max(0) as usize];
        }
        for i in 0..new_frames.max(0) as usize {
            for c in 0..ch as usize {
                let v = fresh[i * ch as usize + c] as f64 * 3.0517578125e-05;
                if c == 0 {
                    data.left[i] = v as f32;
                } else {
                    data.right[i] = v as f32;
                }
            }
        }
    }
    let played_frames = data.left.len() as i64;
    let starts = played_starts(s, frames);
    let played_lengths: Vec<i64> = (0..starts.len())
        .map(|i| {
            if i + 1 < starts.len() {
                1.max(starts[i + 1] as i64 - starts[i] as i64)
            } else {
                played_frames - starts[i] as i64
            }
        })
        .collect();
    if s.fade_in_ms != 0 || s.fade_out_ms != 0 {
        let per_ms = (data.sample_rate / 1000.0) as f32;
        let fin = (s.fade_in_ms as f32 * per_ms) as f64;
        let fout = (s.fade_out_ms as f32 * per_ms) as f64;
        let fin = fin.round_ties_even() as i64;
        let fout = fout.round_ties_even() as i64;
        for i in 0..starts.len() {
            let start = starts[i] as i64;
            let length = played_lengths[i];
            if length <= 0 {
                continue;
            }
            let a = fin.min(length);
            fade_region(&mut data, start, start + a - 1, true);
            let b = fout.min(length);
            let from = start + length - b;
            fade_region(&mut data, from, from + b - 1, false);
        }
    }
    data
}

/// What the sampler voice needs: the slice starts (fractions of the prepared
/// sample), the first note and "play to end".
pub fn configure_sampler(def: &mut ChannelDef, s: &State, frames: i64) {
    def.sampler.slices.clear();
    let scaled = s.stretch != 0 && s.method < 2;
    let factor = if scaled { stretch_factor(s.stretch) as f64 } else { 1.0 };
    let original_frames = if scaled { (frames as f64 / factor).round_ties_even() as i64 } else { frames };
    let starts = played_starts(s, original_frames);
    let mut played = vec![-1i32; starts.len()];
    if frames > 0 {
        for i in 0..starts.len() {
            let p = starts[i];
            if p >= 0 && (p as i64) < frames {
                played[i] = def.sampler.slices.len() as i32;
                def.sampler.slices.push(p as f32 / frames as f32);
            }
        }
    }
    def.sampler.slice_first_key = first_note(s);
    def.sampler.slice_keys = key_table(s)
        .into_iter()
        .map(|k| if k >= 0 && (k as usize) < played.len() { played[k as usize] } else { -1 })
        .collect();
    def.sampler.slices_to_end = s.play_to_end != 0;
    def.sampler.slices_cut_at_end = true;
    if s.voice_block.len() == 364 {
        let mut block = [0i32; 85];
        for (i, v) in block.iter_mut().enumerate() {
            *v = i32::from_le_bytes(s.voice_block[i * 4..i * 4 + 4].try_into().unwrap());
        }
        def.sampler.fl_channel = block.iter().map(|v| *v).collect();
        for off in [0x15c, 0x160, 0x168] {
            let v = i32::from_le_bytes(s.voice_block[off..off + 4].try_into().unwrap());
            def.sampler.fl_channel.push(v);
        }
        def.sampler.fl_channel.push(96);
    }
    def.sampler.pitch = (def.sampler.pitch + s.pitch_cents as f32 / 100.0).clamp(-24.0, 24.0);
}

/// A new Fruity Slicer state for a sample: one slice at the start, FL's defaults.
pub fn fresh(path: &str, sample_rate: i32) -> State {
    let mut s = State { path: path.to_string(), sample_rate, ..State::default() };
    s.slices.push(Slice::default());
    s.animate = 1;
    s.declick = 1;
    s.fade_out_ms = 4;
    s
}

/// The first note FL plays from (`FUN_00769900`): 60, an octave lower while
/// the last slice would pass key 124.
pub fn first_note(s: &State) -> i32 {
    let mut note = 60;
    let n = s.slices.len() as i32;
    while !(note - 1 + n < 125 || note < 12) {
        note -= 12;
    }
    note
}

/// The key of slice i (its own key, else the first note + i).
pub fn slice_key(s: &State, index: i32) -> i32 {
    let mut key = if index >= 0 && (index as usize) < s.slices.len() { s.slices[index as usize].key } else { -1 };
    if key < 0 {
        key = first_note(s) + index;
    }
    key.clamp(0, 124)
}

/// FL's key table (`FUN_0076c200`): 125 keys, each the index of the slice it
/// plays or −1. A later slice on the same key wins.
pub fn key_table(s: &State) -> Vec<i32> {
    let mut table = vec![-1; 125];
    for i in 0..s.slices.len() as i32 {
        table[slice_key(s, i) as usize] = i;
    }
    table
}

/// A dumped note ("Dump beat to piano roll").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DumpNote {
    pub start: i64,
    pub length: i64,
    pub key: i32,
    pub velocity: f32,
    pub pan: i32,
    pub pitch_cents: i32,
}

impl Default for DumpNote {
    fn default() -> Self {
        Self { start: 0, length: 1, key: 60, velocity: 0.78125, pan: 0, pitch_cents: 0 }
    }
}

/// `FUN_0076b640` and its two local functions. `random` stands in for
/// Delphi's Random.
pub fn dump_notes(
    s: &State,
    tag: i32,
    frames: i64,
    sample_rate: f64,
    bpm: f64,
    ppq: i32,
    random: &dyn Fn(i32) -> i32,
) -> Vec<DumpNote> {
    let mut notes = Vec::new();
    let n = s.slices.len() as i32;
    if n <= 0 {
        return notes;
    }
    let beats_per_bar = 4;
    let per_frame = if frames != 0 {
        (((ppq * beats_per_bar) as f32 * s.length_beats) / frames as f32) / 4.0
    } else {
        0.0
    };
    let mut stereo = -16;
    let mut threshold = -(ppq / 8);
    let step = ppq / 4;
    let repeat = if tag < 13 { 1 } else { 1 << (tag - 12) };
    let real_time = if tag == 9 {
        (frames as f64 / (sample_rate * 60.0)) as f32 * bpm as f32 * ppq as f32
    } else {
        0.0
    };
    let to_ticks = |position: i32| -> f32 {
        if tag == 9 {
            position as f32 * real_time / frames as f32
        } else {
            position as f32 * per_frame
        }
    };
    let place = |t: f32| -> i32 {
        if tag == 2 || tag == 3 {
            let q = (t / step as f32).round_ties_even() as i32;
            let mut r = q * step;
            if tag == 3 && (q & 1) == 1 {
                r += step / 3;
            }
            r
        } else {
            t.round_ties_even() as i32
        }
    };
    let mut times = Vec::new();
    for slice in &s.slices {
        times.push(if slice.beat < 0.0 || tag == 9 {
            place(to_ticks(slice.position))
        } else {
            place(slice.beat as f32 * ppq as f32)
        });
    }
    times.push(if tag == 9 {
        real_time.round_ties_even() as i32
    } else {
        ((s.length_beats * ppq as f32 * beats_per_bar as f32) / 4.0).round_ties_even() as i32
    });
    for i in 0..n {
        let start = times[i as usize] as i64;
        let mut length = i32::MAX;
        for t in &times {
            if (*t as i64) > start {
                length = length.min(*t - start as i32);
            }
        }
        let mut note = DumpNote { start, length: if length == i32::MAX { 1 } else { length as i64 }, ..DumpNote::default() };
        let mut index = i;
        if tag == 1 {
            index = n - i - 1;
        } else if tag == 4 {
            index = random(n);
        } else if tag == 5 {
            index = 0;
        } else if tag == 10 {
            index = i - 1;
        } else if tag == 11 {
            index = i + 1;
        }
        index = (index + n) % n;
        note.key = slice_key(s, index);
        if tag == 6 {
            if note.start < threshold as i64 {
                note.velocity = 0.7421875;
            } else {
                note.velocity = 0.859375;
                threshold += ppq;
            }
        } else if tag == 7 {
            if threshold as i64 <= note.start {
                if note.start < (threshold + ppq) as i64 {
                    note.pitch_cents = 300;
                } else {
                    threshold += ppq * 2;
                }
            }
        } else if tag == 8 {
            note.pan = stereo;
            stereo = -stereo;
        } else if tag == 12 {
            note.pan = random(17) - 8;
            note.velocity = (random(20) + 90) as f32 / 128.0;
            note.pitch_cents = random(801) - 200;
        }
        if repeat > 1 {
            let first = note.start;
            let whole = note.length;
            let mut at = first;
            for k in 1..=repeat {
                let next = first + (k as i64 * whole) / repeat as i64;
                let mut part = note;
                part.start = at;
                part.length = 1.max(next - at);
                notes.push(part);
                at = next;
            }
        } else {
            notes.push(note);
        }
    }
    notes
}

/// Slice starts every `beats` beats of a sample that lasts `state.length_beats`.
pub fn grid_slices(s: &State, frames: i64, beats: f64) -> Vec<i32> {
    let mut starts = Vec::new();
    if frames <= 0 || beats <= 0.0 || s.length_beats <= 0.0 {
        return vec![0];
    }
    let frames_per_beat = frames as f64 / s.length_beats as f64;
    let mut b = 0.0;
    while b * frames_per_beat < frames as f64 - 0.5 {
        starts.push((b * frames_per_beat).round_ties_even() as i32);
        b += beats;
    }
    starts
}

/// "Zero-cross check slices": each start moved to the nearest zero crossing
/// of the left channel.
pub fn zero_cross_slices(starts: &[i32], sample: &SampleData) -> Vec<i32> {
    let frames = sample.frames() as i64;
    let x = sample.left_data();
    let crossing = |i: i64| i <= 0 || i >= frames || (x[i as usize - 1] <= 0.0) != (x[i as usize] <= 0.0);
    let mut out = Vec::new();
    for s in starts {
        let s = *s as i64;
        let mut best = s;
        for d in 0..4096 {
            if crossing(s - d) {
                best = s - d;
                break;
            }
            if crossing(s + d) {
                best = s + d;
                break;
            }
        }
        out.push(best.clamp(0, (frames - 1).max(0)) as i32);
    }
    out
}
