//! Plugin delay compensation (PDC), in the per-edge model FL uses. Port of `core/Pdc.{h,cpp}`
//! (the plan; the audio-thread DelayLine is not ported yet).
//!
//! In routing order:
//!   inAlign[T] = max(latency of the instruments feeding T, outLat[S] of each S -> T)
//!   outLat[T]  = inAlign[T] + sum of the latencies of T's enabled effects
//! and each edge (instrument -> track, track -> track) delays by what's missing to reach the
//! destination's inAlign. The longest path is never delayed.

use super::mixer::{EffectSlot, LatencyBypass, MixerTrack, MAX_TRACK_LATENCY_MS};
use super::song::{fruity_sends_of, slot_connections, Song};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PdcPlan {
    pub channel_delay: Vec<i32>, // per channel, in samples
    pub send_delay: Vec<Vec<i32>>, // [track][k]: k = 0 Master, k = 1 + i for sends[i], then one per Fruity Send slot
    pub in_align: Vec<i32>,
    pub out_lat: Vec<i32>,
    // [track][slot]: how late a slot's input is (inAlign plus the active slots before it)
    pub slot_input: Vec<Vec<i32>>,
    // [track][slot]: the delay each side input of a slot needs to line up (side-chain, 2nd side-chain,
    // Connections main / side source)
    pub side_delay: Vec<Vec<[i32; 4]>>,
    // [track]: how late an insert's audio is when its fader, pan and routes act on it
    pub level_lag: Vec<i32>,
    pub total: i32,
    pub current_latency: i32,
}

impl PdcPlan {
    pub fn any(&self) -> bool {
        self.channel_delay.iter().any(|&d| d > 0)
            || self.side_delay.iter().flatten().any(|s| s.iter().any(|&d| d > 0))
            || self.send_delay.iter().flatten().any(|&d| d > 0)
    }
}

// A track's manual latency in samples (FL rounds ms × rate / 1000).
pub fn manual_latency_samples(track: &MixerTrack, sample_rate: f64) -> i32 {
    let ms = track.latency_ms.clamp(-MAX_TRACK_LATENCY_MS, MAX_TRACK_LATENCY_MS);
    if ms == 0.0 || !(sample_rate > 0.0) {
        return 0;
    }
    (ms as f64 * sample_rate * 0.001).round() as i32
}

// The latency the effect slots of insert `track` add to what passes through it.
pub fn insert_effects_latency(plan: &PdcPlan, song: &Song, track: i32, sample_rate: f64) -> i32 {
    if track < 0
        || track as usize >= plan.out_lat.len()
        || track as usize >= plan.in_align.len()
        || track as usize >= song.mixer.size()
    {
        return 0;
    }
    let t = track as usize;
    if t < plan.level_lag.len() {
        return (plan.level_lag[t] - plan.in_align[t]).max(0);
    }
    (plan.out_lat[t] - plan.in_align[t] - manual_latency_samples(&song.mixer[t], sample_rate)).max(0)
}

// The inserts a slot of insert `track` listens to besides its own input: side-chain, 2nd side-chain,
// routed Connections main / side source; -1 = none.
pub fn side_sources(song: &Song, track: i32, slot: &EffectSlot) -> [i32; 4] {
    let n = song.mixer.size() as i32;
    let valid = |source: i32| if source > 0 && source < n && source != track { source } else { -1 };
    let mut s = [valid(slot.sidechain), valid(slot.sidechain2), -1, -1];
    if slot.kind == super::mixer::EffectKind::Plugin {
        let c = slot_connections(song, track, slot);
        if c.routed {
            s[2] = valid(c.main_source);
            s[3] = valid(c.side_source);
        }
    }
    s
}

fn effects_latency(song: &Song, t: i32, slot_latency: &[Vec<i32>], automatic: bool) -> i32 {
    let mut sum = 0;
    if t < song.mixer.size() as i32 && t < slot_latency.len() as i32 {
        let slots = &song.mixer[t as usize].effects;
        for s in 0..slots.size().min(slot_latency[t as usize].len()) {
            if song.slot_active_on(&song.mixer[t as usize], &slots[s]) {
                sum += if automatic { slot_latency[t as usize][s].max(0) } else { 0 };
            }
        }
    }
    sum
}

// The latency of a Fruity Send slot's signal: the insert's input plus the enabled slots before it.
fn tap_latency(song: &Song, plan: &PdcPlan, t: i32, slot: i32, after_slot: bool, slot_latency: &[Vec<i32>], automatic: bool) -> i32 {
    let mut sum = plan.in_align[t as usize];
    if t < slot_latency.len() as i32 {
        let slots = &song.mixer[t as usize].effects;
        let end = if after_slot { slot + 1 } else { slot };
        for s in 0..end.min(slots.size() as i32).min(slot_latency[t as usize].len() as i32) {
            if song.slot_active_on(&song.mixer[t as usize], &slots[s as usize]) {
                sum += if automatic { slot_latency[t as usize][s as usize].max(0) } else { 0 };
            }
        }
    }
    sum
}

#[allow(clippy::too_many_arguments)]
fn align_sides(
    song: &Song,
    plan: &mut PdcPlan,
    sources: &mut [Vec<[i32; 4]>],
    planned: &[bool],
    t: i32,
    slot_latency: &[Vec<i32>],
    automatic: bool,
) {
    if t >= song.mixer.size() as i32 {
        return;
    }
    let slots = &song.mixer[t as usize].effects;
    sources[t as usize].clear();
    sources[t as usize].resize(slots.size(), [-1; 4]);
    let mut before = 0; // the active slots before this one
    for s in 0..slots.size() {
        let list = side_sources(song, t, &slots[s]);
        sources[t as usize][s] = list;
        for source in list {
            if source > 0 && planned[source as usize] {
                plan.in_align[t as usize] = plan.in_align[t as usize].max(plan.out_lat[source as usize] - before);
            }
        }
        if song.slot_active_on(&song.mixer[t as usize], &slots[s])
            && t < slot_latency.len() as i32
            && s < slot_latency[t as usize].len()
            && automatic
        {
            before += slot_latency[t as usize][s].max(0);
        }
    }
}

pub fn compute_pdc(
    song: &Song,
    channel_latency: &[i32],
    slot_latency: &[Vec<i32>],
    sample_rate: f64,
    current_source: i32,
) -> PdcPlan {
    let tracks = (song.mixer.size() as i32).max(1);
    let mut plan = PdcPlan {
        in_align: vec![0; tracks as usize],
        out_lat: vec![0; tracks as usize],
        channel_delay: vec![0; song.channels.size()],
        send_delay: vec![Vec::new(); tracks as usize],
        ..Default::default()
    };

    // FL's Plugin delay compensation › Automatic off: the plan leaves out the instruments' and the
    // effects' latencies; the manual track latencies and the routing still count
    let automatic = song.auto_pdc;
    let channel_lat = |c: usize| if automatic && c < channel_latency.len() { channel_latency[c].max(0) } else { 0 };
    let track_of = |c: &super::channel::ChannelDef| c.mixer_track.clamp(0, tracks - 1);

    // own input latency: the slowest instrument feeding the track
    for (c, channel) in song.channels.iter().enumerate() {
        let t = track_of(channel) as usize;
        plan.in_align[t] = plan.in_align[t].max(channel_lat(c));
    }

    let manual = |t: i32| {
        if t < song.mixer.size() as i32 {
            manual_latency_samples(&song.mixer[t as usize], sample_rate)
        } else {
            0
        }
    };

    let order = song.mixer_order();

    // The listening insert is aligned so each side source arrives no later than the slot's own input.
    let mut planned = vec![false; tracks as usize];
    let mut sources: Vec<Vec<[i32; 4]>> = vec![Vec::new(); tracks as usize];

    // FL's Current (C) track: its slots run in line on its source's output, after the source's fader.
    let mut current_index = -1;
    let mut t = song.mixer.size() as i32 - 1;
    while t > 0 && current_index < 0 {
        if song.mixer[t as usize].current {
            current_index = t;
        }
        t -= 1;
    }
    let current_on = current_index > 0 && current_source >= 0 && current_source < tracks && current_source != current_index;
    plan.current_latency = if current_index > 0 {
        effects_latency(song, current_index, slot_latency, automatic) + manual(current_index)
    } else {
        0
    };
    let current_latency = if current_on { plan.current_latency } else { 0 };
    let current_adds = |t: i32| if current_on && t == current_source { current_latency } else { 0 };

    for &t in &order {
        if t == current_index {
            continue; // (no input, no route: done after its source below)
        }
        align_sides(song, &mut plan, &mut sources, &planned, t, slot_latency, automatic);
        plan.out_lat[t as usize] =
            plan.in_align[t as usize] + effects_latency(song, t, slot_latency, automatic) + manual(t) + current_adds(t);
        planned[t as usize] = true;
        let track = &song.mixer[t as usize];

        if track.to_master {
            plan.in_align[0] = plan.in_align[0].max(plan.out_lat[t as usize]);
        }
        for s in &track.sends {
            if s.target > 0 && s.target < tracks {
                plan.in_align[s.target as usize] = plan.in_align[s.target as usize].max(plan.out_lat[t as usize]);
            }
        }
        // Fruity Send slots leave the chain after the slots before them
        for tap in fruity_sends_of(song, t) {
            let lat = tap_latency(song, &plan, t, tap.slot, tap.after_slot, slot_latency, automatic);
            plan.in_align[tap.target as usize] = plan.in_align[tap.target as usize].max(lat);
        }
    }

    align_sides(song, &mut plan, &mut sources, &planned, 0, slot_latency, automatic);
    plan.out_lat[0] = plan.in_align[0] + effects_latency(song, 0, slot_latency, automatic) + manual(0) + current_adds(0);
    plan.total = plan.out_lat[0].max(0);

    // the Current track's own slots see its source's output as it leaves the source's fader
    if current_index > 0 {
        planned[current_index as usize] = true;
        if current_on {
            plan.in_align[current_index as usize] = plan.out_lat[current_source as usize] - current_latency;
            plan.out_lat[current_index as usize] = plan.out_lat[current_source as usize];
        }
    }

    plan.slot_input = vec![Vec::new(); tracks as usize];
    for t in 0..song.mixer.size() as i32 {
        let slots = &song.mixer[t as usize].effects;
        let mut lags = vec![0; slots.size()];
        let mut run = plan.in_align[t as usize];
        for s in 0..slots.size() {
            lags[s] = run;
            if song.slot_active_on(&song.mixer[t as usize], &slots[s])
                && t < slot_latency.len() as i32
                && s < slot_latency[t as usize].len()
                && automatic
            {
                run += slot_latency[t as usize][s].max(0);
            }
        }
        plan.slot_input[t as usize] = lags;
    }

    plan.level_lag = (0..tracks).map(|t| (plan.out_lat[t as usize] - manual(t) - current_adds(t)).max(0)).collect();

    // the side inputs' delays (sources bypassed "Always" are not delayed, as their routes)
    plan.side_delay = vec![Vec::new(); tracks as usize];
    for t in 0..song.mixer.size() as i32 {
        let list = &sources[t as usize];
        let mut delays = vec![[0; 4]; list.len()];
        for s in 0..list.len().min(plan.slot_input[t as usize].len()) {
            for k in 0..4 {
                let source = list[s][k];
                if source > 0
                    && planned[source as usize]
                    && song.mixer[source as usize].latency_bypass != LatencyBypass::Always
                {
                    delays[s][k] = (plan.slot_input[t as usize][s] - plan.out_lat[source as usize]).max(0);
                }
            }
        }
        plan.side_delay[t as usize] = delays;
    }

    // per-edge delays (what's missing to reach the destination's alignment)
    for (c, channel) in song.channels.iter().enumerate() {
        plan.channel_delay[c] = plan.in_align[track_of(channel) as usize] - channel_lat(c);
    }

    for t in 1..song.mixer.size() as i32 {
        let track = &song.mixer[t as usize];
        let taps = fruity_sends_of(song, t);
        let mut delays = vec![0; 1 + track.sends.len() + taps.len()];
        let bypassed = track.latency_bypass == LatencyBypass::Always;
        delays[0] = if track.to_master && !bypassed {
            (plan.in_align[0] - plan.out_lat[t as usize]).max(0)
        } else {
            0
        };
        for (i, send) in track.sends.iter().enumerate() {
            let target = send.target;
            if target > 0 && target < tracks && !bypassed {
                delays[1 + i] = (plan.in_align[target as usize] - plan.out_lat[t as usize]).max(0);
            }
        }
        for (j, tap) in taps.iter().enumerate() {
            let lat = tap_latency(song, &plan, t, tap.slot, tap.after_slot, slot_latency, automatic);
            delays[1 + track.sends.len() + j] = (plan.in_align[tap.target as usize] - lat).max(0);
        }
        plan.send_delay[t as usize] = delays;
    }

    plan
}

// The samples a live PDC change or an effect slot's on / off switch takes to move from the old
// sound to the new one (a click-free crossfade).
pub fn switch_fade_samples(sample_rate: f64) -> i32 {
    const PI: f64 = std::f64::consts::PI;
    if sample_rate > 0.0 {
        (sample_rate / (100.0 * PI)).ceil().max(1.0) as i32
    } else {
        141
    }
}

// ---- the audio-thread delay line -----------------------------------------------------

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

// Stereo delay line with an integer delay, allocated on creation. `process` does not allocate.
#[derive(Debug)]
pub struct DelayLine {
    delay: i32,
    capacity: i32,
    left: Vec<f32>,
    right: Vec<f32>,
    position: usize,
    quiet: i32,
    // the line this one takes over from after a live PDC change
    previous: Option<Arc<DelayLine>>,
    from: i32,
    wait: i32,
    fade_left: i32,
    fade_length: i32,
    moving: bool,
    adopted: AtomicBool,
    settled_flag: AtomicBool,
}

impl DelayLine {
    pub fn new(delay_samples: i32) -> Self {
        let delay = delay_samples.max(1);
        let capacity = delay;
        Self {
            delay,
            capacity,
            left: vec![0.0; capacity as usize],
            right: vec![0.0; capacity as usize],
            position: 0,
            quiet: capacity,
            previous: None,
            from: 0,
            wait: 0,
            fade_left: 0,
            fade_length: 0,
            moving: false,
            adopted: AtomicBool::new(true),
            settled_flag: AtomicBool::new(true),
        }
    }

    // A line taking over from `before` when a live edit changed this edge's delay.
    pub fn with_previous(delay_samples: i32, before: Option<Arc<DelayLine>>, previous_delay: i32, fade_samples: i32) -> Self {
        let delay = delay_samples.max(0);
        let from = previous_delay.max(0);
        let capacity = 1.max(delay).max(from);
        let wait = (delay - from).max(0);
        let fade_length = fade_samples.max(1);
        let moving = delay != from;
        let adopted = before.is_none() || from == 0;
        let mut line = Self {
            delay,
            capacity,
            left: vec![0.0; capacity as usize],
            right: vec![0.0; capacity as usize],
            position: 0,
            quiet: capacity,
            previous: before,
            from,
            wait,
            fade_left: fade_length,
            fade_length,
            moving,
            adopted: AtomicBool::new(adopted),
            settled_flag: AtomicBool::new(!moving),
        };
        if adopted {
            line.previous = None;
        }
        line
    }

    pub fn length(&self) -> i32 {
        self.delay
    }
    pub fn passes_through(&self) -> bool {
        self.delay == 0 && !self.moving
    }
    pub fn silent(&self) -> bool {
        self.quiet >= self.capacity
    }
    pub fn settled(&self) -> bool {
        self.settled_flag.load(Ordering::Acquire)
    }
    pub fn drop_previous(&mut self) {
        if self.previous.is_some() && self.adopted.load(Ordering::Acquire) {
            self.previous = None;
        }
    }

    fn history_at(&self, age: i32, side: i32) -> f32 {
        if !self.adopted.load(Ordering::Relaxed) {
            return match &self.previous {
                Some(p) if age <= self.from => p.history_at(age, side),
                _ => 0.0,
            };
        }
        if age < 1 || age > self.capacity || (self.delay == 0 && !self.moving) {
            return 0.0;
        }
        let ring = if side == 0 { &self.left } else { &self.right };
        ring[(self.position as i32 - age + self.capacity) as usize % self.capacity as usize]
    }

    fn adopt(&mut self) {
        if let Some(previous) = self.previous.clone() {
            let mut any = false;
            let upto = self.from.min(self.capacity);
            for age in 1..=upto {
                let at = ((self.position as i32 - age + self.capacity) as usize) % self.capacity as usize;
                self.left[at] = previous.history_at(age, 0);
                self.right[at] = previous.history_at(age, 1);
                any = any || self.left[at] != 0.0 || self.right[at] != 0.0;
            }
            self.quiet = if any { 0 } else { self.capacity };
        }
        self.adopted.store(true, Ordering::Release);
    }

    fn tap(&self, side: i32, d: i32, input: f32) -> f32 {
        if d == 0 {
            return input;
        }
        let ring = if side == 0 { &self.left } else { &self.right };
        ring[((self.position as i32 - d + self.capacity) as usize) % self.capacity as usize]
    }

    fn run_move_in_place(&mut self, buf_l: &mut [f32], buf_r: &mut [f32], level: f32, n: usize) {
        for i in 0..n {
            let in_l = buf_l[i] * level;
            let in_r = buf_r[i] * level;
            let mut out_l = self.tap(0, self.delay, in_l);
            let mut out_r = self.tap(1, self.delay, in_r);
            if self.moving {
                let old_l = self.tap(0, self.from, in_l);
                let old_r = self.tap(1, self.from, in_r);
                if self.wait > 0 {
                    self.wait -= 1;
                    out_l = old_l;
                    out_r = old_r;
                } else {
                    let g = (self.fade_length - self.fade_left + 1) as f32 / self.fade_length as f32;
                    out_l = old_l + (out_l - old_l) * g;
                    out_r = old_r + (out_r - old_r) * g;
                    self.fade_left -= 1;
                    if self.fade_left <= 0 {
                        self.moving = false;
                    }
                }
            }
            self.left[self.position] = in_l;
            self.right[self.position] = in_r;
            self.position = (self.position + 1) % self.capacity as usize;
            buf_l[i] = out_l;
            buf_r[i] = out_r;
        }
        if !self.moving {
            self.settled_flag.store(true, Ordering::Release);
        }
    }

    fn run_move_mix(
        &mut self,
        source: Option<(&[f32], &[f32])>,
        level: f32,
        dest_l: &mut [f32],
        dest_r: &mut [f32],
        n: usize,
    ) {
        for i in 0..n {
            let (in_l, in_r) = match source {
                Some((sl, sr)) => (sl[i] * level, sr[i] * level),
                None => (0.0, 0.0),
            };
            let mut out_l = self.tap(0, self.delay, in_l);
            let mut out_r = self.tap(1, self.delay, in_r);
            if self.moving {
                let old_l = self.tap(0, self.from, in_l);
                let old_r = self.tap(1, self.from, in_r);
                if self.wait > 0 {
                    self.wait -= 1;
                    out_l = old_l;
                    out_r = old_r;
                } else {
                    let g = (self.fade_length - self.fade_left + 1) as f32 / self.fade_length as f32;
                    out_l = old_l + (out_l - old_l) * g;
                    out_r = old_r + (out_r - old_r) * g;
                    self.fade_left -= 1;
                    if self.fade_left <= 0 {
                        self.moving = false;
                    }
                }
            }
            self.left[self.position] = in_l;
            self.right[self.position] = in_r;
            self.position = (self.position + 1) % self.capacity as usize;
            dest_l[i] += out_l;
            dest_r[i] += out_r;
        }
        if !self.moving {
            self.settled_flag.store(true, Ordering::Release);
        }
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        if !self.adopted.load(Ordering::Relaxed) {
            self.adopt();
        }
        if self.delay == 0 && !self.moving {
            return;
        }
        if self.moving || self.capacity != self.delay {
            self.run_move_in_place(l, r, 1.0, n);
            self.quiet = 0;
            return;
        }
        let mut done = 0;
        while done < n {
            let run = (n - done).min((self.delay - self.position as i32) as usize);
            for i in 0..run {
                std::mem::swap(&mut self.left[self.position + i], &mut l[done + i]);
                std::mem::swap(&mut self.right[self.position + i], &mut r[done + i]);
            }
            done += run;
            self.position = (self.position + run) % self.delay as usize;
        }
        self.quiet = 0;
    }

    pub fn clear(&mut self) {
        if !self.adopted.load(Ordering::Relaxed) {
            self.adopted.store(true, Ordering::Release);
        }
        if self.moving {
            self.moving = false;
            self.wait = 0;
            self.fade_left = 0;
            self.settled_flag.store(true, Ordering::Release);
        }
        if self.quiet >= self.capacity {
            return;
        }
        self.left.fill(0.0);
        self.right.fill(0.0);
        self.quiet = self.capacity;
    }

    pub fn mix_into(
        &mut self,
        source: Option<(&[f32], &[f32])>,
        level: f32,
        dest_l: &mut [f32],
        dest_r: &mut [f32],
    ) {
        let n = dest_l.len().min(dest_r.len());
        if !self.adopted.load(Ordering::Relaxed) {
            self.adopt();
        }
        if self.delay == 0 && !self.moving {
            if let Some((sl, sr)) = source {
                for i in 0..n {
                    dest_l[i] += sl[i] * level;
                    dest_r[i] += sr[i] * level;
                }
            }
            return;
        }
        if source.is_none() {
            if self.quiet >= self.capacity {
                if self.moving {
                    self.moving = false;
                    self.wait = 0;
                    self.fade_left = 0;
                    self.settled_flag.store(true, Ordering::Release);
                }
                return;
            }
            self.quiet = self.capacity.min(self.quiet + n as i32);
        } else {
            self.quiet = 0;
        }
        if self.moving || self.capacity != self.delay {
            self.run_move_mix(source, level, dest_l, dest_r, n);
            return;
        }
        let mut done = 0;
        while done < n {
            let run = (n - done).min((self.delay - self.position as i32) as usize);
            match source {
                Some((sl, sr)) => {
                    for i in 0..run {
                        dest_l[done + i] += self.left[self.position + i];
                        dest_r[done + i] += self.right[self.position + i];
                        self.left[self.position + i] = sl[done + i] * level;
                        self.right[self.position + i] = sr[done + i] * level;
                    }
                }
                None => {
                    for i in 0..run {
                        dest_l[done + i] += self.left[self.position + i];
                        dest_r[done + i] += self.right[self.position + i];
                        self.left[self.position + i] = 0.0;
                        self.right[self.position + i] = 0.0;
                    }
                }
            }
            done += run;
            self.position = (self.position + run) % self.delay as usize;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cowvector::CowVector;
    use crate::song::mixer::EffectKind;

    #[test]
    fn a_chain_delays_only_up_to_its_destination() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(3));
        // a 100-sample instrument on track 1, a 50-sample effect on it
        let channel_latency = vec![100];
        s.channels.push(Default::default());
        s.channels.edit()[0].mixer_track = 1;
        s.mixer.edit()[1].effects.push(EffectSlot::default());
        let slot_latency = vec![vec![], vec![50], vec![], vec![]];
        let plan = compute_pdc(&s, &channel_latency, &slot_latency, 44100.0, -1);
        // track 1: input 100, output 150; Master gets it
        assert_eq!(plan.in_align[1], 100);
        assert_eq!(plan.out_lat[1], 150);
        assert_eq!(plan.in_align[0], 150);
        assert_eq!(plan.total, 150);
        // the instrument's edge needs no delay: the track's input waits for it
        assert_eq!(plan.channel_delay[0], 0);
        assert_eq!(plan.slot_input[1], vec![100]);
        assert_eq!(plan.level_lag[1], 150);
        // the send from track 1 to Master is not delayed (Master already waits for it)
        assert_eq!(plan.send_delay[1][0], 0);
        assert!(plan.any()); // (the instrument's edge)
        // Automatic off: no instrument or effect latency
        s.auto_pdc = false;
        let plan = compute_pdc(&s, &channel_latency, &slot_latency, 44100.0, -1);
        assert_eq!(plan.total, 0);
        assert_eq!(plan.channel_delay[0], 0);
        assert!(!plan.any());
    }

    #[test]
    fn a_side_chain_source_lines_up() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(3));
        s.mixer.edit()[1].effects.push(EffectSlot { kind: EffectKind::Eq, sidechain: 2, ..Default::default() });
        s.mixer.edit()[2].effects.push(EffectSlot::default());
        let plan = compute_pdc(&s, &[], &[vec![], vec![0], vec![40], vec![]], 0.0, -1);
        // track 2's output (40) is later than track 1's input (0): track 1 waits for it
        assert_eq!(plan.in_align[1], 40);
        assert_eq!(plan.side_delay[1][0][0], 0);
        assert_eq!(side_sources(&s, 1, &s.mixer[1].effects[0]), [2, -1, -1, -1]);
    }

    #[test]
    fn manual_latency_and_the_fade() {
        let mut t = MixerTrack::default();
        t.latency_ms = 10.0;
        assert_eq!(manual_latency_samples(&t, 48000.0), 480);
        assert_eq!(manual_latency_samples(&t, 0.0), 0);
        t.latency_ms = 0.0;
        assert_eq!(manual_latency_samples(&t, 48000.0), 0);
        assert!(switch_fade_samples(44100.0) > 0);
        assert_eq!(switch_fade_samples(44100.0), 141);
        assert_eq!(switch_fade_samples(48000.0), 153);
        assert_eq!(switch_fade_samples(0.0), 141);
    }

    #[test]
    fn delay_line_delays_and_passes_through() {
        let mut line = DelayLine::new(4);
        let mut l = [1.0f32, 0.0, 0.0, 0.0, 0.0, 0.0];
        let mut r = [1.0f32, 0.0, 0.0, 0.0, 0.0, 0.0];
        line.process(&mut l, &mut r);
        assert_eq!(l, [0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        let mut d_l = [0.0f32; 6];
        let mut d_r = [0.0f32; 6];
        let src_l = [2.0f32, 2.0, 2.0, 2.0, 2.0, 2.0];
        let src_r = src_l;
        line.mix_into(Some((&src_l, &src_r)), 0.5, &mut d_l, &mut d_r);
        assert_eq!(d_l, [0.0, 0.0, 0.0, 0.0, 1.0, 1.0]);
        assert!(!line.silent());
        line.clear();
        assert!(line.silent());
        let mut l = [0.0f32; 4];
        let mut r = [0.0f32; 4];
        line.process(&mut l, &mut r);
        assert_eq!(l, [0.0; 4]);
    }

    #[test]
    fn delay_line_moves_to_a_new_delay() {
        let mut old = Arc::new(DelayLine::new(4));
        let mut l = [1.0f32, 0.0, 0.0, 0.0];
        let mut r = [1.0f32, 0.0, 0.0, 0.0];
        Arc::get_mut(&mut old).unwrap().process(&mut l, &mut r);
        let mut line = DelayLine::with_previous(2, Some(old), 4, 2);
        assert!(line.length() == 2 && !line.passes_through());
        let mut l = [5.0f32, 5.0, 5.0, 5.0];
        let mut r = l;
        line.process(&mut l, &mut r);
        // the old line's history came over; the crossfade ends after two samples
        assert!(!line.settled() || line.length() == 2);
        line.drop_previous();
        let mut line = DelayLine::with_previous(0, None, 0, 2);
        assert!(line.passes_through());
        let mut l = [3.0f32, 4.0];
        let mut r = l;
        line.process(&mut l, &mut r);
        assert_eq!(l, [3.0, 4.0]);
    }
}
