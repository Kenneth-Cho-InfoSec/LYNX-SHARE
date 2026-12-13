//! Port of `src/core/HostNotePitch.h`: a note's fine pitch as FL's wrapper sends it to hosted
//! plugins (VST2/MIDI, VST3, CLAP).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// VST2, AU, anything that takes MIDI notes
    Midi,
    Vst3,
    Clap,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sent {
    /// The MIDI key the note goes out on (0..127).
    pub key: i32,
    /// Cents on top of it (VST3 NoteOnEvent::tuning; MIDI-only formats drop it).
    pub tuning: f32,
}

impl Default for Sent {
    fn default() -> Self {
        Self { key: 60, tuning: 0.0 }
    }
}

/// `key` the note's key, `cents` its own fine pitch (the piano roll's, not the channel's).
pub fn of(key: i32, cents: f32, format: Format) -> Sent {
    let cents = if cents.is_finite() { cents } else { 0.0 };
    // (single precision, as FL: (Final.Pitch + 6000) * 0.01f with Final.Pitch in cents from C5)
    let pitch = ((key - 60) as f32 * 100.0 + cents + 6000.0) * 0.01;
    // Round: ties to even (cvtsd2si); Trunc: towards zero (cvttsd2si)
    let whole = match format {
        Format::Clap => pitch.trunc(),
        _ => pitch.round_ties_even(),
    };
    let mut s = Sent::default();
    s.key = whole.clamp(0.0, 127.0) as i32;
    s.tuning = if matches!(format, Format::Vst3) {
        (pitch - whole) * 100.0
    } else {
        0.0
    };
    s
}

#[derive(Clone, Copy, Debug)]
struct SlotI8 {
    keys: [i8; 4],
    count: i32,
}

impl Default for SlotI8 {
    fn default() -> Self {
        Self { keys: [0; 4], count: 0 }
    }
}

#[derive(Clone, Copy, Debug)]
struct SlotF32 {
    tunings: [f32; 4],
    count: i32,
}

impl Default for SlotF32 {
    fn default() -> Self {
        Self { tunings: [0.0; 4], count: 0 }
    }
}

#[derive(Clone, Copy, Debug)]
struct SlotU32 {
    ids: [u32; 8],
    count: i32,
}

impl Default for SlotU32 {
    fn default() -> Self {
        Self { ids: [0; 8], count: 0 }
    }
}

fn drop_i8(a: &mut [i8; 4], count: &mut i32) {
    let mut i = 1;
    while i < *count {
        a[(i - 1) as usize] = a[i as usize];
        i += 1;
    }
    *count -= 1;
}

fn drop_f32(a: &mut [f32; 4], count: &mut i32) {
    let mut i = 1;
    while i < *count {
        a[(i - 1) as usize] = a[i as usize];
        i += 1;
    }
    *count -= 1;
}

fn drop_u32(a: &mut [u32; 8], count: &mut i32) {
    let mut i = 1;
    while i < *count {
        a[(i - 1) as usize] = a[i as usize];
        i += 1;
    }
    *count -= 1;
}

/// The key each sounding note went out on, so its note off goes to the same one; per played key,
/// oldest first. Plus the tunings/tags waiting for the VST3 host.
#[derive(Clone, Debug)]
pub struct SentKeys {
    played: Box<[SlotI8; 128]>,
    sent: Box<[SlotF32; 128]>,
    on_tags: Box<[SlotU32; 128]>,
    off_tags: Box<[SlotU32; 128]>,
}

impl Default for SentKeys {
    fn default() -> Self {
        Self::new()
    }
}

impl SentKeys {
    pub fn new() -> Self {
        Self {
            played: Box::new([SlotI8::default(); 128]),
            sent: Box::new([SlotF32::default(); 128]),
            on_tags: Box::new([SlotU32::default(); 128]),
            off_tags: Box::new([SlotU32::default(); 128]),
        }
    }

    pub fn on(&mut self, key: i32, s: Sent) {
        let p = &mut self.played[(key & 127) as usize];
        if p.count == p.keys.len() as i32 {
            drop_i8(&mut p.keys, &mut p.count);
        }
        let idx = p.count as usize;
        p.keys[idx] = s.key as i8;
        p.count += 1;

        let t = &mut self.sent[(s.key & 127) as usize];
        if t.count == t.tunings.len() as i32 {
            drop_f32(&mut t.tunings, &mut t.count);
        }
        let idx = t.count as usize;
        t.tunings[idx] = s.tuning;
        t.count += 1;
    }

    /// The key the oldest sounding note of `key` went out on (`key` itself if none).
    pub fn off(&mut self, key: i32) -> i32 {
        let p = &mut self.played[(key & 127) as usize];
        if p.count == 0 {
            return key;
        }
        let k = p.keys[0] as i32;
        drop_i8(&mut p.keys, &mut p.count);
        k
    }

    /// The key the newest sounding note of `key` went out on (`key` itself if none).
    pub fn sent_for(&self, key: i32) -> i32 {
        let p = &self.played[(key & 127) as usize];
        if p.count == 0 {
            key
        } else {
            p.keys[(p.count - 1) as usize] as i32
        }
    }

    /// The VST3 host's note on for `sent_key`: its tuning (0 when none waits).
    pub fn take_tuning(&mut self, sent_key: i32) -> f32 {
        let t = &mut self.sent[(sent_key & 127) as usize];
        if t.count == 0 {
            return 0.0;
        }
        let v = t.tunings[0];
        drop_f32(&mut t.tunings, &mut t.count);
        v
    }

    pub fn clear_tunings(&mut self) {
        for t in self.sent.iter_mut() {
            t.count = 0;
        }
    }

    pub fn tag(&mut self, note_on: bool, sent_key: i32, id: u32) {
        let arr = if note_on { &mut self.on_tags } else { &mut self.off_tags };
        let t = &mut arr[(sent_key & 127) as usize];
        if t.count == t.ids.len() as i32 {
            drop_u32(&mut t.ids, &mut t.count);
        }
        let idx = t.count as usize;
        t.ids[idx] = id;
        t.count += 1;
    }

    pub fn take_tag(&mut self, note_on: bool, sent_key: i32) -> u32 {
        let arr = if note_on { &mut self.on_tags } else { &mut self.off_tags };
        let t = &mut arr[(sent_key & 127) as usize];
        if t.count == 0 {
            return 0;
        }
        let id = t.ids[0];
        drop_u32(&mut t.ids, &mut t.count);
        id
    }

    pub fn clear_tags(&mut self) {
        self.on_tags = Box::new([SlotU32::default(); 128]);
        self.off_tags = Box::new([SlotU32::default(); 128]);
    }

    pub fn clear(&mut self) {
        self.played = Box::new([SlotI8::default(); 128]);
        self.sent = Box::new([SlotF32::default(); 128]);
        self.clear_tags();
    }
}

/// FL-wrapper MIDI velocity for a note on in FL-levels projects: `Round(velocity * 128)` (ties to
/// even), clamped to 1..127. A velocity 0 note-on is a note-off on the wire.
pub fn fl_wrapper_velocity(velocity: f32) -> i32 {
    if !(velocity > 0.0) {
        return 1;
    }
    let v = (velocity.min(1.0) * 128.0) as f64;
    let v = v.round_ties_even() as i32;
    if v < 1 { 1 } else if v > 127 { 127 } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_round_key_and_tuning_as_fl() {
        // VST3: +70 cents on C4 (60) -> key 61, tuning -30
        let s = of(60, 70.0, Format::Vst3);
        assert_eq!(s.key, 61);
        assert!((s.tuning - (-30.0)).abs() < 0.01, "{}", s.tuning);
        // MIDI/VST2: same key, no tuning
        let m = of(60, 70.0, Format::Midi);
        assert_eq!(m.key, 61);
        assert_eq!(m.tuning, 0.0);
        // CLAP: truncates toward zero in pitch space (key stays 60 at +70 cents? pitch = 60.7, trunc=60)
        let c = of(60, 70.0, Format::Clap);
        assert_eq!(c.key, 60);
        assert_eq!(c.tuning, 0.0);
        // negative cents
        let s2 = of(60, -30.0, Format::Vst3);
        assert_eq!(s2.key, 60);
        assert!((s2.tuning - (-30.0)).abs() < 0.01, "{}", s2.tuning);
        // non-finite cents treated as 0
        let nan = of(64, f32::NAN, Format::Vst3);
        assert_eq!(nan.key, 64);
        assert_eq!(nan.tuning, 0.0);
    }

    #[test]
    fn sent_keys_tracks_oldest_and_tuning() {
        let mut sk = SentKeys::new();
        // same played key sent to different host keys
        sk.on(60, Sent { key: 60, tuning: 10.0 });
        sk.on(60, Sent { key: 61, tuning: -20.0 });
        assert_eq!(sk.sent_for(60), 61);
        assert_eq!(sk.off(60), 60); // oldest
        assert_eq!(sk.off(60), 61);
        assert_eq!(sk.off(60), 60); // none -> returns key itself
        // tunings queued per sent key
        assert!((sk.take_tuning(60) - 10.0).abs() < 0.001);
        assert!((sk.take_tuning(61) - (-20.0)).abs() < 0.001);
        assert_eq!(sk.take_tuning(61), 0.0);
    }

    #[test]
    fn tags_queue_in_order_per_sent_key() {
        let mut sk = SentKeys::new();
        sk.tag(true, 60, 11);
        sk.tag(true, 60, 22);
        sk.tag(false, 60, 33);
        assert_eq!(sk.take_tag(true, 60), 11);
        assert_eq!(sk.take_tag(true, 60), 22);
        assert_eq!(sk.take_tag(true, 60), 0);
        assert_eq!(sk.take_tag(false, 60), 33);
        sk.tag(true, 61, 9);
        sk.clear_tags();
        assert_eq!(sk.take_tag(true, 61), 0);
    }

    #[test]
    fn fl_wrapper_velocity_matches_rounding() {
        // 100/128 -> 100 (ties-to-even path gives 100.0 exactly)
        assert_eq!(fl_wrapper_velocity(100.0 / 128.0), 100);
        assert_eq!(fl_wrapper_velocity(1.0), 127); // 128 rounds/clamps to 127
        assert_eq!(fl_wrapper_velocity(0.0), 1);
        assert_eq!(fl_wrapper_velocity(-0.1), 1);
        assert_eq!(fl_wrapper_velocity(f32::NAN), 1);
        // small but positive
        assert_eq!(fl_wrapper_velocity(0.001), 1);
    }
}
