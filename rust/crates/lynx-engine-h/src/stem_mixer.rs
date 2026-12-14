//! The one-pass stem mixer and its plan. Port of `StemTap` / `StemMixer` / `planStemTap` of
//! `src/core/ExportOptions.{h,cpp}`.
//!
//! A split-mixer-tracks export can be made from one render of the whole song by tapping each insert's output:
//! `StemTap` says what a stem render's Master adds up (its own channels' sum, then the routes that feed it, each
//! through its delay), `plan_stem_tap` decides whether that is valid for one insert, and `StemMixer` reproduces
//! that Master from the taps of the shared render, block by block.

use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};
use lynx_core::song::mixer::{slot_send_target, EffectKind, EffectSlot, PatcherDoc};
use lynx_core::song::pdc::{compute_pdc, DelayLine};
use lynx_core::song::session_ids::refs::targets_insert;
use lynx_core::song::song::{fruity_sends_of, slot_connections, Song};
use lynx_core::song::values::MAX_SLOT_SENDS;

/// One insert whose output a stem render's Master hears.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StemTapInput {
    pub track: i32,
    /// Its route level into the Master (the stem render's)
    pub level: f32,
    /// The stem render's delay on that route (samples)
    pub delay: i32,
}

/// How (or why not) one render's taps make a stem.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StemTap {
    pub ok: bool,
    /// When not ok: what the stem's own render does differently
    pub why: String,
    /// In the order the stem render's Master adds them (after its own channels)
    pub inputs: Vec<StemTapInput>,
    /// The stem render's delay compensation total (its export trims that much)
    pub latency: i32,
}

/// The stem render's Master made from the shared render's taps.
pub struct StemMixer {
    plan: StemTap,
    lines: Vec<Option<DelayLine>>,
}

impl StemMixer {
    pub fn new(plan: StemTap) -> Self {
        let lines = plan.inputs.iter().map(|input| if input.delay > 0 { Some(DelayLine::new(input.delay)) } else { None }).collect();
        Self { plan, lines }
    }

    pub fn plan(&self) -> &StemTap {
        &self.plan
    }

    /// `master_l / master_r`: the shared render's Master input before its routes (None = silence);
    /// `tap_left / tap_right[k]`: input k's tap for this block. Writes the stem render's Master.
    pub fn mix(
        &mut self,
        master_l: Option<&[f32]>,
        master_r: Option<&[f32]>,
        tap_left: &[Option<&[f32]>],
        tap_right: &[Option<&[f32]>],
        out_l: &mut [f32],
        out_r: &mut [f32],
    ) {
        let n = out_l.len().min(out_r.len());
        for i in 0..n {
            out_l[i] = master_l.map_or(0.0, |m| m[i]);
            out_r[i] = master_r.map_or(0.0, |m| m[i]);
        }
        for k in 0..self.plan.inputs.len() {
            let level = self.plan.inputs[k].level;
            let source = match (tap_left.get(k).copied().flatten(), tap_right.get(k).copied().flatten()) {
                (Some(sl), Some(sr)) => Some((sl, sr)),
                _ => None,
            };
            if let Some(line) = self.lines[k].as_mut() {
                line.mix_into(source, level, out_l, out_r);
                continue;
            }
            if let Some((sl, sr)) = source {
                for i in 0..n {
                    out_l[i] += sl[i] * level;
                    out_r[i] += sr[i] * level;
                }
            }
        }
    }
}

fn on_master(t: &AutomationTarget) -> bool {
    targets_insert(t) && t.index == 0
}

fn is_route_to_master(t: &AutomationTarget, from: i32) -> bool {
    t.kind == AutomationTargetKind::MixerSend && t.index == from && t.slot == 0
}

fn patcher_acts_outside(p: &PatcherDoc) -> bool {
    p.nodes.iter().any(|n| {
        !n.generator
            && (n.effect.kind == EffectKind::HardwareInsert
                || (n.effect.kind == EffectKind::Patcher && patcher_acts_outside(&n.effect.patcher)))
    })
}

// A slot that acts outside its insert (moves other controls, plays through hardware): when its insert is heard in
// one render and silenced in the other, what it does differs (RackRenderer's canMeterSilenced list).
fn acts_outside(slot: &EffectSlot) -> bool {
    match slot.kind {
        EffectKind::HardwareInsert
        | EffectKind::FormulaController
        | EffectKind::XyController
        | EffectKind::XyzController
        | EffectKind::ControlSurface
        | EffectKind::PeakController => true,
        EffectKind::Patcher => patcher_acts_outside(&slot.patcher),
        _ => false,
    }
}

fn sources_of(song: &Song, t: i32) -> Vec<i32> {
    let n = song.mixer.size() as i32;
    let mut out = Vec::new();
    for src in 1..n {
        if src == t {
            continue;
        }
        let mut feeds = song.routes(src, t);
        for fx in song.mixer[src as usize].effects.iter() {
            for o in 0..MAX_SLOT_SENDS {
                if !feeds {
                    feeds = slot_send_target(fx, o) == t;
                }
            }
        }
        if !feeds {
            for tap in fruity_sends_of(song, src) {
                feeds = feeds || tap.target == t;
            }
        }
        if feeds {
            out.push(src);
        }
    }
    for fx in song.mixer[t as usize].effects.iter() {
        let c = slot_connections(song, t, fx);
        for source in [
            fx.sidechain,
            fx.sidechain2,
            if c.routed { c.main_source } else { -1 },
            if c.routed { c.side_source } else { -1 },
        ] {
            if source > 0 && source < n && source != t {
                out.push(source);
            }
        }
    }
    out
}

fn closure_of(song: &Song, t: i32) -> Vec<bool> {
    let mut seen = vec![false; song.mixer.size()];
    let mut stack = vec![t];
    while let Some(u) = stack.pop() {
        for src in sources_of(song, u) {
            let idx = src as usize;
            if idx < seen.len() && !seen[idx] {
                seen[idx] = true;
                stack.push(src);
            }
        }
    }
    seen
}

fn vca_muted(song: &Song, track: i32) -> bool {
    let mut pending: Vec<usize> = song
        .vcas
        .iter()
        .enumerate()
        .filter(|(_, v)| v.members.contains(&track))
        .map(|(i, _)| i)
        .collect();
    let mut seen = vec![false; song.vcas.len()];
    while let Some(i) = pending.pop() {
        if i >= seen.len() || seen[i] {
            continue;
        }
        seen[i] = true;
        let v = &song.vcas[i];
        if v.muted {
            return true;
        }
        if v.parent >= 0 && (v.parent as usize) < song.vcas.len() {
            pending.push(v.parent as usize);
        }
    }
    false
}

fn audible_in(song: &Song) -> Vec<bool> {
    let solo = song.solo_audible();
    let mut out = vec![true; song.mixer.size()];
    for t in 0..out.len().min(solo.len()) {
        out[t] = solo[t] && (t == 0 || !vca_muted(song, t as i32));
    }
    out
}

/// The plan of insert `track`'s stem from a render of `shared` (the song that render plays: solos cleared).
/// Port of `planStemTap` of `src/core/ExportOptions.cpp`.
pub fn plan_stem_tap(shared: &Song, track: i32, channel_latency: &[i32], slot_latency: &[Vec<i32>], sample_rate: f64) -> StemTap {
    let mut out = StemTap::default();
    let fail = |out: &mut StemTap, why: &str| {
        out.ok = false;
        out.why = why.to_string();
        out.inputs.clear();
    };
    let n = shared.mixer.size() as i32;
    if track <= 0 || track >= n {
        fail(&mut out, "not an insert");
        return out;
    }
    if shared.mixer.iter().any(|m| m.solo) {
        fail(&mut out, "a solo in the shared render");
        return out;
    }
    // C++ also rejects stand-ins / frozen channels; the Rust Song model has no standins.
    if shared.mixer[track as usize].muted {
        fail(&mut out, "the insert is muted (its own render plays it)");
        return out;
    }
    if shared.mixer.iter().any(|m| m.current && !m.effects.is_empty()) {
        fail(&mut out, "the Current track");
        return out;
    }

    let other_automation = shared.automations.iter().any(|a| {
        let t = a.target;
        match t.kind {
            AutomationTargetKind::ChannelVolume | AutomationTargetKind::ChannelPan => {
                t.index >= 0 && (t.index as usize) < shared.channels.size()
            }
            AutomationTargetKind::MixerVolume | AutomationTargetKind::MixerPan => t.index > 0 && t.index < n,
            _ => false,
        }
    });
    for a in shared.automations.iter() {
        if on_master(&a.target) && !other_automation {
            fail(&mut out, "the Master is automated (the song's only automation)");
            return out;
        }
    }
    for p in &shared.patterns {
        for lane in &p.events {
            if on_master(&lane.target) {
                fail(&mut out, "the Master has pattern events");
                return out;
            }
        }
    }
    for m in &shared.modulators {
        for r in &m.routes {
            if on_master(&r.target) {
                fail(&mut out, "the Master is modulated");
                return out;
            }
        }
    }
    for fx in shared.mixer[0].effects.iter() {
        if acts_outside(fx) {
            fail(&mut out, "a controller on the Master");
            return out;
        }
    }
    for u in 0..n {
        for tap in fruity_sends_of(shared, u) {
            if tap.target == 0 {
                fail(&mut out, "a slot sends to the Master");
                return out;
            }
        }
    }
    if !fruity_sends_of(shared, 0).is_empty() {
        fail(&mut out, "the Master sends");
        return out;
    }

    let stem = Song::make_bounce_song(shared, track);
    let heard_shared = audible_in(shared);
    let heard_stem = audible_in(&stem);

    for u in 1..n {
        let uu = u as usize;
        if heard_shared[uu] != heard_stem[uu] {
            for fx in shared.mixer[uu].effects.iter() {
                if acts_outside(fx) {
                    fail(&mut out, "a controller on an insert the stem render silences");
                    return out;
                }
            }
        }
    }

    let mut feeds_master = vec![false; n as usize];
    for u in 1..n {
        let uu = u as usize;
        let m = &stem.mixer[uu];
        if !m.to_master || m.muted || !heard_stem[uu] {
            continue;
        }
        feeds_master[uu] = true;
        let reach = closure_of(shared, u);
        if reach[uu] {
            fail(&mut out, "a loop in the routing");
            return out;
        }
        if u != track && reach[track as usize] {
            fail(&mut out, "an insert fed by this one also goes to the Master");
            return out;
        }
        for m2 in 1..n {
            let m2u = m2 as usize;
            if reach[m2u] && heard_shared[m2u] != heard_stem[m2u] {
                out.ok = false;
                out.inputs.clear();
                out.why = format!(
                    "insert {m2} ({}) reaches insert {u} (a side-chain or a connection), and the stem's own render silences it",
                    shared.mixer[m2u].name
                );
                return out;
            }
        }
        if !heard_shared[uu] {
            fail(&mut out, "an input silenced in the shared render");
            return out;
        }
        for a in shared.automations.iter() {
            if is_route_to_master(&a.target, u) {
                fail(&mut out, "an automated route to the Master");
                return out;
            }
        }
        for p in &shared.patterns {
            for lane in &p.events {
                if is_route_to_master(&lane.target, u) {
                    fail(&mut out, "an automated route to the Master");
                    return out;
                }
            }
        }
        for mo in &shared.modulators {
            for r in &mo.routes {
                if is_route_to_master(&r.target, u) {
                    fail(&mut out, "a modulated route to the Master");
                    return out;
                }
            }
        }
    }

    let plan_shared = compute_pdc(shared, channel_latency, slot_latency, sample_rate, -1);
    let plan_stem = compute_pdc(&stem, channel_latency, slot_latency, sample_rate, -1);
    for (c, ch) in shared.channels.iter().enumerate() {
        let t = ch.mixer_track.clamp(0, (n - 1).max(0));
        if t == 0 && c < plan_shared.channel_delay.len() && c < plan_stem.channel_delay.len() && plan_shared.channel_delay[c] != plan_stem.channel_delay[c] {
            fail(&mut out, "the Master's own channels are compensated differently");
            return out;
        }
    }
    if plan_stem.total != plan_shared.total
        && shared.channels.iter().any(|c| {
            c.instrument == lynx_core::song::channel::InstrumentKind::Vfx
                || c.instrument == lynx_core::song::channel::InstrumentKind::Patcher
        })
    {
        fail(&mut out, "a VFX channel and another latency");
        return out;
    }

    out.ok = true;
    out.why.clear();
    out.latency = plan_stem.total;
    for u in stem.mixer_order() {
        if u > 0 && u < n && feeds_master[u as usize] {
            let delays = &plan_stem.send_delay[u as usize];
            out.inputs.push(StemTapInput {
                track: u,
                level: stem.mixer[u as usize].master_level,
                delay: delays.first().copied().unwrap_or(0),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::{Automation, AutomationPoint, AutomationTarget, AutomationTargetKind};
    use lynx_core::song::clip::{Clip, ClipKind};
    use lynx_core::song::meter::PPQ;
    use lynx_core::song::mixer::{EffectKind, EffectSlot, MixerSend};
    use lynx_core::song::note::Note;
    use lynx_core::song::project::PlayMode;
    use lynx_core::song::song::Song;

    fn plan(inputs: Vec<StemTapInput>) -> StemTap {
        StemTap { ok: true, why: String::new(), inputs, latency: 0 }
    }

    #[test]
    fn sums_the_master_channels_and_the_routes() {
        let mut mixer = StemMixer::new(plan(vec![StemTapInput { track: 1, level: 0.5, delay: 0 }]));
        let (ml, mr) = ([0.1f32, 0.2], [0.3f32, 0.4]);
        let (tl, tr) = ([0.4f32, 0.6], [0.8f32, 1.0]);
        let (mut ol, mut or) = ([0.0f32; 2], [0.0f32; 2]);
        mixer.mix(Some(&ml), Some(&mr), &[Some(&tl)], &[Some(&tr)], &mut ol, &mut or);
        assert_eq!(ol, [0.3, 0.5]);
        for (got, want) in or.iter().zip([0.7f32, 0.9]) {
            assert!((got - want).abs() < 1e-6);
        }
    }

    #[test]
    fn silence_when_the_master_input_is_none() {
        let mut mixer = StemMixer::new(plan(vec![StemTapInput { track: 2, level: 1.0, delay: 0 }]));
        let (tl, tr) = ([1.0f32], [2.0f32]);
        let (mut ol, mut or) = ([9.0f32], [9.0f32]);
        mixer.mix(None, None, &[Some(&tl)], &[Some(&tr)], &mut ol, &mut or);
        assert_eq!((ol[0], or[0]), (1.0, 2.0));
        // a missing tap adds nothing
        let (mut ol, mut or) = ([0.0f32], [0.0f32]);
        mixer.mix(None, None, &[None], &[None], &mut ol, &mut or);
        assert_eq!((ol[0], or[0]), (0.0, 0.0));
    }

    fn s190gj_song() -> Song {
        let mut s = Song::make_default();
        s.mixer = Song::default_mixer(7).into(); // the Master and inserts 1-7
        for i in 0..s.channels.size() {
            s.channels[i].mixer_track = i as i32 + 1;
        }
        let mut hat2 = s.channels[2].clone();
        hat2.name = "Hat on the Master".into();
        hat2.mixer_track = 0;
        hat2.pan = -0.4;
        s.channels.push(hat2);
        let last = s.channels.size() as i32 - 1;
        let p = &mut s.patterns[0];
        for step in [1, 5, 9, 13] {
            p.toggle_step(last, step, false);
        }
        for step in [4, 12] {
            p.toggle_step(3, step, false); // the snare
        }
        for k in 0..4i64 {
            p.notes.push(lynx_core::song::note::Note {
                start: k * PPQ,
                length: PPQ - 60,
                channel: 4,
                key: 57 + 3 * k as i32,
                velocity: 0.9,
                ..Default::default()
            });
        }
        p.sort_notes();

        let comp = EffectSlot { kind: EffectKind::Compressor, ..Default::default() };
        s.mixer[1].effects.push(comp.clone());
        s.mixer[2].to_master = false;
        s.mixer[2].sends = vec![lynx_core::song::mixer::MixerSend { target: 6, level: 1.0, ..Default::default() }];
        s.mixer[3].sends = vec![lynx_core::song::mixer::MixerSend { target: 7, level: 0.5, ..Default::default() }];
        s.mixer[3].latency_ms = 3.0;
        s.mixer[3].volume = 0.6;
        s.mixer[3].pan = 0.3;
        s.mixer[4].effects.push(EffectSlot { kind: EffectKind::Delay, ..Default::default() });
        s.mixer[4].latency_ms = 5.0;
        s.mixer[4].sends = vec![lynx_core::song::mixer::MixerSend { target: 6, level: 0.7, ..Default::default() }];
        s.mixer[4].master_level = 0.8;
        let mut keyed = comp.clone();
        keyed.sidechain = 1; // the synth ducks under the kick: insert 1 does not feed insert 5
        keyed.params[0] = 0.1; // (a low threshold and a high ratio: the ducking is heard)
        keyed.params[1] = 0.8;
        s.mixer[5].effects.push(keyed);
        s.mixer[6].effects.push(EffectSlot { kind: EffectKind::Distortion, ..Default::default() });
        s.mixer[7].effects.push(EffectSlot { kind: EffectKind::Reverb, ..Default::default() });

        let mut a = lynx_core::song::automation::Automation::default();
        a.target = AutomationTarget { kind: AutomationTargetKind::MixerPan, index: 3, ..Default::default() };
        a.points = vec![
            lynx_core::song::automation::AutomationPoint { tick: 0, value: 0.2, tension: 0.0, ..Default::default() },
            lynx_core::song::automation::AutomationPoint { tick: 8 * PPQ, value: 0.9, tension: 0.0, ..Default::default() },
        ].into();
        s.automations.push(a);
        s.playlist.clear();
        for bar in 0..2i64 {
            let mut c = lynx_core::song::clip::Clip::default();
            c.pattern = 0;
            c.start = bar * 4 * PPQ;
            c.length = 4 * PPQ;
            s.playlist.push(c);
        }
        let mut ac = lynx_core::song::clip::Clip::default();
        ac.kind = lynx_core::song::clip::ClipKind::Automation;
        ac.automation = 0;
        ac.length = 8 * PPQ;
        ac.track = 1;
        s.playlist.push(ac);
        s.mode = lynx_core::song::project::PlayMode::Song;
        s
    }

    #[test]
    fn plan_says_which_stems_one_render_makes() {
        let s = s190gj_song();
        let channels = vec![0i32; s.channels.size()];
        let mut slots: Vec<Vec<i32>> = Vec::new();
        for t in 0..s.mixer.size() {
            slots.push(vec![0i32; s.mixer[t].effects.size()]);
        }
        let plan = |song: &Song, t: i32| plan_stem_tap(song, t, &channels, &slots, 48000.0);

        for t in 1..=7 {
            assert!(plan(&s, t).ok, "track {t} should be ok: {}", plan(&s, t).why);
        }
        // the synth's compressor listens to the kick: its stem render plays the kick unheard (owner decision 2026-11-14,
        // FL's split render: the stem stays ducked), so the one render makes it too, from the synth's insert alone
        let p5 = plan(&s, 5);
        assert_eq!(p5.inputs.len(), 1);
        assert_eq!(p5.inputs[0].track, 5);
        let keyed = Song::make_bounce_song(&s, 5);
        assert!(keyed.mixer[1].solo && !keyed.mixer[1].to_master && keyed.mixer[1].sends.is_empty());
        assert!(!Song::make_bounce_song(&s, 2).mixer[1].solo); // (no key: as before)
        assert!(!plan(&s, 0).ok && !plan(&s, 8).ok);
        // insert 1's stem: itself, at 0 dB, delayed to the Master's alignment (5 ms of insert 4's latency, at 48 kHz)
        let one = plan(&s, 1);
        assert_eq!(one.inputs.len(), 1);
        assert_eq!(one.inputs[0].track, 1);
        assert!((one.inputs[0].level - 1.0).abs() < 1e-6);
        assert_eq!(one.inputs[0].delay, 240);
        assert_eq!(one.latency, 240);
        // the bus: its own output and insert 4's, which feeds it and goes to the Master too (its own render hears both)
        let bus = plan(&s, 6);
        assert_eq!(bus.inputs.len(), 2);
        assert!(bus.inputs.iter().any(|i| i.track == 4 && (i.level - 0.8).abs() < 1e-6));
        // insert 2 goes only to the bus: its stem render sends it to the Master at 0 dB
        let p2 = plan(&s, 2);
        assert_eq!(p2.inputs.len(), 1);
        assert_eq!(p2.inputs[0].track, 2);

        // what makes a stem need its own render
        let mut muted = s.clone();
        muted.mixer[1].muted = true;
        assert!(!plan(&muted, 1).ok && plan(&muted, 2).ok);
        let mut soloed = s.clone();
        soloed.mixer[3].solo = true;
        assert!(!plan(&soloed, 1).ok);
        let mut master_auto = s.clone();
        master_auto.automations[0].target = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 0, ..Default::default() };
        assert!(!plan(&master_auto, 1).ok); // (the only automation: the stem render's blocks would be cut otherwise)
        master_auto.automations.push(s.automations[0].clone());
        assert!(plan(&master_auto, 1).ok);
        let mut route_auto = s.clone();
        route_auto.automations[0].target = AutomationTarget { kind: AutomationTargetKind::MixerSend, index: 1, slot: 0, ..Default::default() };
        assert!(!plan(&route_auto, 1).ok && plan(&route_auto, 3).ok);
        let mut peak_ctl = s.clone();
        peak_ctl.mixer[3].effects.push(EffectSlot { kind: EffectKind::PeakController, ..Default::default() });
        assert!(!plan(&peak_ctl, 1).ok); // insert 3 is silenced in insert 1's render: its controller would stop
        let mut sources = s.clone();
        sources.mixer[6].solo_sources = false; // FL's plain solo: the bus alone, without what feeds it
        assert!(!plan(&sources, 6).ok);
    }

    #[test]
    fn a_delayed_route_arrives_later() {
        let mut mixer = StemMixer::new(plan(vec![StemTapInput { track: 1, level: 1.0, delay: 2 }]));
        let (tl, tr) = ([1.0f32, 2.0, 3.0, 4.0], [0.0f32; 4]);
        let (mut ol, mut or) = ([0.0f32; 4], [0.0f32; 4]);
        mixer.mix(None, None, &[Some(&tl)], &[Some(&tr)], &mut ol, &mut or);
        assert_eq!(ol, [0.0, 0.0, 1.0, 2.0]);
    }
}
