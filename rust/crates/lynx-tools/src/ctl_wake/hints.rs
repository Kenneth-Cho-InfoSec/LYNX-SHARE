//! `hintsFor` of `tools/CtlWake.h`: the hand-written groups of settings per engine that wake a
//! section (the hint table the wake search tries), matched by control name in the editor list.
//!
//! The C++ reads three things from the engines: `harmorParamOffset` / `morphineParamOffset`
//! (the `lynx-dsp-b` ports), `transistorBassSelectProgram` (ported here as the trimmed
//! `parseState` it needs), the Tetra / Helix / Braid defaults and matrix layouts (the
//! `lynx-core-g` wavetable port, `lynx-formats`' Braid defaults, and a local port of Tetra's
//! defaults from `core/FmSynth.cpp`), and the C++ `flAccess` global (here the
//! `morphine_factory_data` argument: `None` is the null `flAccess`, and the Morphine hint's
//! apply then does nothing, as in the C++).

use std::sync::Arc;

use lynx_core::song::channel::{ChannelDef, InstrumentKind};

use super::Hint;
use crate::ctl_audit::Control;

/// A `named` call's sets: literals (`&str` names) or built names (`String`s).
trait IntoSets {
    fn into_sets(self) -> Vec<(String, f32)>;
}
impl IntoSets for Vec<(&str, f32)> {
    fn into_sets(self) -> Vec<(String, f32)> {
        self.into_iter().map(|(n, x)| (n.to_string(), x)).collect()
    }
}
impl IntoSets for Vec<(String, f32)> {
    fn into_sets(self) -> Vec<(String, f32)> {
        self
    }
}

/// The groups that wake a section, per engine (the controls are matched by name in the editor list).
/// The C++ `hintsFor`. `morphine_factory_data` is the `flAccess` root the Morphine hint builds its
/// sample path from (`None`: that hint's apply is a no-op).
pub fn hints_for(
    kind: InstrumentKind,
    controls: &[Control],
    morphine_factory_data: Option<&str>,
) -> Vec<Hint> {
    struct B<'a> {
        out: Vec<Hint>,
        controls: &'a [Control],
    }
    impl<'a> B<'a> {
        fn idx(&self, name: &str) -> i32 {
            for k in self.controls {
                if k.name == name {
                    return k.index;
                }
            }
            -1
        }
        /// The C++ `named`: resolve each set's name to its control index, keep the hint when it
        /// has a set or a pattern. Returns whether the hint was pushed.
        fn named(&mut self, note: String, sets: Vec<(String, f32)>, pat: &str) -> bool {
            let mut h = Hint {
                note,
                sets: Vec::new(),
                pattern: pat.to_string(),
                apply: None,
                scope: String::new(),
            };
            for (n, v) in sets {
                let i = self.idx(&n);
                if i >= 0 {
                    h.sets.push((i, v));
                }
            }
            if !h.sets.is_empty() || !h.pattern.is_empty() {
                self.out.push(h);
                true
            } else {
                false
            }
        }
        /// `out.back().apply = ...` for the hint the last `named` pushed (nothing when it pushed
        /// none: with the real editor list every routed hint has sets, so this never differs).
        fn apply_last(&mut self, f: Arc<dyn Fn(&mut ChannelDef) + Send + Sync>) {
            if let Some(h) = self.out.last_mut() {
                h.apply = Some(f);
            }
        }
    }
    let mut b = B {
        out: Vec::new(),
        controls,
    };
    // the `named` shorthand; sets may be literals or built strings
    macro_rules! named {
        ($note:expr, $sets:expr) => {
            b.named($note.to_string(), IntoSets::into_sets($sets), "")
        };
        ($note:expr, $sets:expr, $pat:expr) => {
            b.named($note.to_string(), IntoSets::into_sets($sets), $pat)
        };
    }
    fn nsv(v: Vec<(String, f32)>) -> Vec<(String, f32)> {
        v
    }

    match kind {
        InstrumentKind::Harmor => {
            // part B on (its enable byte: misc + 0x44 after the part's 386 parameters and 0x30 order bytes)
            b.out.push(Hint {
                note: "part B switched on".to_string(),
                apply: Some(Arc::new(|d: &mut ChannelDef| {
                    let at = lynx_dsp_b::harmor::harmor_param_offset(d.plugin_state.as_slice(), 1, 0);
                    let st = d.plugin_state.edit();
                    if at >= 0 && (at as usize) + 4 * 386 + 0x30 + 0x44 < st.len() {
                        st[(at as usize) + 4 * 386 + 0x30 + 0x44] = 1;
                    }
                })),
                ..Default::default()
            });
        }
        InstrumentKind::Ogun => {
            // the delay's tempo sync: P27·0.3125/tempo vs P27/384 are the same time at 120 BPM (Ogun.cpp designDelay)
            named!("the delay on at 97 BPM", vec![("Delay on", 1.0f32)], "pat:bpm");
        }
        InstrumentKind::Kepler => {
            // the LFO only matters routed (DCO / VCF LFO up); retrig and phase only at a note hit while it runs
            named!(
                "the LFO on the pitch, retriggered by a note after a gap",
                vec![
                    ("DCO LFO", 1.0f32),
                    ("LFO retrig", 1.0f32),
                    ("LFO rate", 0.6f32),
                    ("LFO phase", 0.5f32),
                    ("LFO sync", 0.0f32),
                    ("LFO trig mode", 0.0f32),
                    ("LFO delay", 0.0f32),
                ],
                "pat:gap"
            );
        }
        InstrumentKind::Slayer => {
            // FL Slayer's own wheel (parameter 28, sent as CC 1) bends the pitch in glissando mode
            named!(
                "glissando on with Slayer's wheel up",
                vec![("Glissando", 1.0f32), ("Pitchbend 2", 127.0f32)]
            );
        }
        InstrumentKind::Sawer => {
            // a modulation slot acts with a source LYNX feeds (velocity) and an audible destination (the cutoff)
            for k in 1..=6 {
                let slot = format!("Mod {k}");
                let three: Vec<Control> = controls
                    .iter()
                    .filter(|c| {
                        c.name == format!("{slot} source")
                            || c.name == format!("{slot} amount")
                            || c.name == format!("{slot} destination")
                    })
                    .cloned()
                    .collect();
                if three.len() != 3 {
                    continue;
                }
                let slot2 = slot.clone();
                b.out.push(Hint {
                    note: format!("{slot}: velocity to the cutoff at full amount"),
                    pattern: "pat:vel:0.2".to_string(),
                    apply: Some(Arc::new(move |d: &mut ChannelDef| {
                        for c in &three {
                            let v = if c.name == format!("{slot2} source") {
                                1.0
                            } else if c.name == format!("{slot2} amount") {
                                1.0
                            } else {
                                27.0
                            };
                            c.set(d, v);
                        }
                    })),
                    ..Default::default()
                });
            }
        }
        InstrumentKind::Toxic => {
            // the two effect slots: each type with its slot on (ToxicFx.cpp: 0 delay, 1 chorus, 2 reverb, 3 flanger, 4 phaser,
            // 5 lo-fi); the delay's sync only differs from its free time away from 120 BPM
            for sl in 1..=2 {
                for t in 0..6 {
                    let n = format!("FX {sl}");
                    let note = format!("{n} on as type {t}");
                    let on = format!("{n} on");
                    let ty = format!("{n} type");
                    named!(
                        note.clone(),
                        nsv(vec![(on.clone(), 1.0f32), (ty, t as f32)]),
                        if t == 0 { "pat:long+pat:bpm" } else { "pat:long" }
                    );
                    if let Some(h) = b.out.last_mut() {
                        if h.note == note {
                            h.scope = format!("{n} ");
                        }
                    }
                }
            }
            // the flanger's inverted feedback needs feedback; a delay's time is heard with its sync off
            for sl in 1..=2 {
                let n = format!("FX {sl}");
                let on = format!("{n} on");
                let ty = format!("{n} type");
                named!(
                    format!("{n} a flanger with feedback"),
                    nsv(vec![
                        (on.clone(), 1.0f32),
                        (ty.clone(), 3.0f32),
                        (format!("{n} flanger feedback"), 1.0f32),
                        (format!("{n} flanger mix"), 1.0f32),
                    ]),
                    "pat:long"
                );
                named!(
                    format!("{n} a free-running delay"),
                    nsv(vec![
                        (on, 1.0f32),
                        (ty, 0.0f32),
                        (format!("{n} delay sync"), 0.0f32),
                        (format!("{n} delay mix"), 1.0f32),
                        (format!("{n} delay feedback"), 0.5f32),
                    ]),
                    "pat:long"
                );
            }
            // the SEQ page: FL's Default has every step a rest ("---"), so the sequencer plays silence until a step holds a
            // note; a step's own value is heard once another step sounds, the order switches once the steps differ
            for first in 1..=2 {
                named!(
                    format!("the sequencer playing, step {first} a note"),
                    nsv(vec![
                        ("Seq play".to_string(), 1.0f32),
                        (format!("Seq step {first}"), 26.0f32 / 50.0f32),
                    ]),
                    "pat:vlong"
                );
                named!(
                    format!("the sequencer playing 64 steps, step {first} a note"),
                    nsv(vec![
                        ("Seq play".to_string(), 1.0f32),
                        ("Seq steps".to_string(), 1.0f32),
                        (format!("Seq step {first}"), 26.0f32 / 50.0f32),
                    ]),
                    "pat:vlong"
                );
            }
            {
                let cs: Vec<Control> = controls.to_vec();
                b.out.push(Hint {
                    note: "the sequencer playing 64 rising steps".to_string(),
                    pattern: "pat:vlong".to_string(),
                    apply: Some(Arc::new(move |d: &mut ChannelDef| {
                        for k in &cs {
                            if k.name == "Seq play" {
                                k.set(d, 1.0);
                            }
                            for i in 1..=64 {
                                if k.name == format!("Seq step {i}") {
                                    k.set(d, (26 + (i * 5) % 24) as f32 / 50.0);
                                }
                            }
                        }
                    })),
                    ..Default::default()
                });
            }
            // a modulation slot: LFO 1 on the cutoff (destination 1 + parameter 15) at +100. (A velocity source acts only
            // when its destination is next set: FUN_1800413f0 reads the slots in setParam, the LFOs every chunk)
            for k in 1..=8 {
                let n = format!("Mod {k}");
                // (the source is set by apply, which a move of the source itself then overrides: its far end, CC 127,
                // is never sent, so it is heard against the LFO it replaces)
                let cs: Vec<Control> = controls.to_vec();
                let n2 = n.clone();
                b.out.push(Hint {
                    note: format!("{n}: LFO 1 on the cutoff"),
                    pattern: "pat:long".to_string(),
                    apply: Some(Arc::new(move |d: &mut ChannelDef| {
                        for c in &cs {
                            if c.name == format!("{n2} source")
                                || c.name == format!("{n2} destination")
                                || c.name == format!("{n2} amount")
                                || c.name == "Cutoff"
                                || c.name == "LFO 1 speed"
                            {
                                let v = if c.name == format!("{n2} source") {
                                    2.0
                                } else if c.name == format!("{n2} destination") {
                                    16.0
                                } else if c.name == format!("{n2} amount") {
                                    1.0
                                } else if c.name == "Cutoff" {
                                    0.3
                                } else {
                                    0.5
                                };
                                c.set(d, v);
                            }
                        }
                    })),
                    scope: format!("{n} "),
                    ..Default::default()
                });
            }
            // an operator on its own: its start phase (free run off), its envelope's decay (no sustain)
            for o in 1..=6 {
                let n = format!("Osc {o}");
                // (a start phase is heard against another operator at the same pitch, both restarting theirs)
                let m = format!("Osc {}", o % 6 + 1);
                named!(
                    format!("{n} sounding with {m}, both restarting their phase"),
                    nsv(vec![
                        (format!("{n} on"), 1.0f32),
                        (format!("{n} mix"), 1.0f32),
                        (format!("{n} free run"), 0.0f32),
                        (format!("{m} on"), 1.0f32),
                        (format!("{m} mix"), 1.0f32),
                        (format!("{m} free run"), 0.0f32),
                        (format!("{m} coarse"), 0.5f32),
                        (format!("{n} coarse"), 0.5f32),
                        (format!("{m} fine"), 0.5f32),
                        (format!("{n} fine"), 0.5f32),
                    ])
                );
                let note2 = format!("{n} sounding, decaying to silence");
                named!(
                    note2.clone(),
                    nsv(vec![
                        (format!("{n} on"), 1.0f32),
                        (format!("{n} mix"), 1.0f32),
                        (format!("{n} attack"), 0.0f32),
                        (format!("{n} sustain"), 0.0f32),
                    ]),
                    "pat:long"
                );
                if let Some(h) = b.out.last_mut() {
                    if h.note == note2 {
                        h.scope = format!("{n} "); // (the pair's hint stays open: it wakes the other operator's phase too)
                    }
                }
            }
            named!(
                "the filter envelope decaying onto a low cutoff",
                vec![
                    ("Filter env amount", 1.0f32),
                    ("Filter attack", 0.0f32),
                    ("Filter sustain", 0.0f32),
                    ("Cutoff", 0.2f32),
                ],
                "pat:long"
            );
            // (the LFOs restart while no voice sounds unless free: the release short enough for the gap to be silent)
            named!(
                "LFO 1 on the cutoff, a note after a gap",
                vec![
                    ("Filter LFO 1 amount", 1.0f32),
                    ("LFO 1 speed", 0.5f32),
                    ("Release", 0.0f32),
                ],
                "pat:gap"
            );
            named!(
                "LFO 2 on the pitch, a note after a gap",
                vec![
                    ("LFO 2 to pitch", 1.0f32),
                    ("LFO 2 speed", 0.5f32),
                    ("Release", 0.0f32),
                ],
                "pat:gap"
            );
        }
        InstrumentKind::Transistorbass => {
            // with the sequencer on, a note picks the program it plays (key = program, REA_rodada169g2; a chord: its last
            // key) and the page edits the state's program: play the edited one alone, its 16 steps gated and on rising notes so each field is heard
            let ranged = |name: &str, x: f32| -> f32 {
                for k in controls {
                    if k.name == name {
                        return k.low + x * (k.high - k.low);
                    }
                }
                0.0
            };
            for variant in 0..3 {
                let note = match variant {
                    0 => "the sequencer on, the note playing the edited program".to_string(),
                    1 => "the sequencer on, the edited program's 16 steps gated on rising notes".to_string(),
                    _ => "the sequencer on, every step gated and accented".to_string(),
                };
                let cs: Vec<Control> = controls.to_vec();
                let ranges: Vec<(String, f32)> = (1..=16)
                    .map(|i| {
                        let n = format!("Step {i} note");
                        (n.clone(), ranged(&n, (i % 12) as f32 / 11.0 * 0.09))
                    })
                    .collect();
                b.out.push(Hint {
                    note,
                    pattern: "pat:one+pat:long".to_string(),
                    apply: Some(Arc::new(move |d: &mut ChannelDef| {
                        transistor_bass_select_program(d.plugin_state.edit(), 60);
                        for k in &cs {
                            if k.name == "Sequencer" {
                                k.set(d, 1.0);
                            }
                            if variant != 0 {
                                for i in 1..=16 {
                                    let n = format!("Step {i}");
                                    if k.name == format!("{n} gate") {
                                        k.set(d, 1.0);
                                    }
                                    if variant == 1 {
                                        if let Some((_, v)) = ranges.iter().find(|(nm, _)| nm == &k.name) {
                                            k.set(d, *v);
                                        }
                                    } else if k.name == format!("{n} accent") {
                                        k.set(d, 1.0);
                                    }
                                }
                            }
                        }
                    })),
                    ..Default::default()
                });
            }
            named!(
                "the delay on, the sequencer off",
                vec![("Sequencer", 0.0f32), ("Delay on", 1.0f32)],
                "pat:long"
            );
        }
        InstrumentKind::Drumaxx => {
            // a pad's layers up and every key hit (the Default Kit's pads 11…16 sit outside 36…51), then retriggered and
            // with each velocity modulation on a target
            for pad in 1..=16 {
                let n = format!("Pad {pad}");
                let up: Vec<(String, f32)> = vec![
                    (format!("{n} volume"), 1.0f32),
                    (format!("{n} mute"), 0.0f32),
                    (format!("{n} SOF level"), 1.0f32),
                    (format!("{n} Mid level"), 1.0f32),
                    (format!("{n} High level"), 1.0f32),
                    (format!("{n} Mallet amp"), 1.0f32),
                ];
                let first = b.out.len();
                named!(format!("{n}'s layers up"), nsv(up.clone()), "pat:allkeys");
                named!(
                    format!("{n}'s layers up, hit again"),
                    nsv(up.clone()),
                    "pat:allkeys+pat:retrig"
                );
                // the MID band's envelope (its decay, the "Mid attack" knob) only moves its level / frequency modulation,
                // the LOW band's resonance only acts with the band on (frequency above 0), and the mallet noise's seed
                // only at a hit with pad 1's Noise Retrig on (the engine reads pad 1's for every pad, REA_rodada67 §6.2)
                let mut more = up.clone();
                for kv in [
                    (format!("{n} Mid level mod"), 1.0f32),
                    (format!("{n} Mid freq mod"), 1.0f32),
                    (format!("{n} Low freq"), 0.5f32),
                    (format!("{n} Mallet noise"), 1.0f32),
                    ("Pad 1 Mallet retrig".to_string(), 1.0f32),
                ] {
                    more.push(kv);
                }
                named!(
                    format!("{n}'s layers up, its MID modulated, LOW on, the noise reseeded"),
                    nsv(more),
                    "pat:allkeys"
                );
                for j in 1..=4 {
                    let mut v = up.clone();
                    v.push((format!("{n} Vel mod {j} target"), 28.0f32));
                    v.push((format!("{n} Vel mod {j} value"), 1.0f32));
                    named!(
                        format!("{n}'s velocity modulation {j} on its pitch"),
                        nsv(v),
                        "pat:allkeys+pat:vel:0.2"
                    );
                }
                for i in first..b.out.len() {
                    b.out[i].scope = format!("{n} "); // (only this pad's controls)
                }
            }
            named!(
                "the master EQ on with bands raised",
                vec![("EQ on", 1.0f32), ("EQ band 1", 1.0f32), ("EQ band 5", 1.0f32)],
                "pat:allkeys"
            );
            named!("the master EQ on", vec![("EQ on", 1.0f32)], "pat:allkeys");
            named!(
                "the limiter on, hit hard",
                vec![("Limiter on", 1.0f32), ("Master", 1.0f32)],
                "pat:allkeys+pat:vel:1"
            );
        }
        InstrumentKind::KeplerExo => {
            // Release mode: in mono, letting the first note go restarts the envelopes on the one still held (or not);
            // heard with the amplifier on envelope 1 and a slow attack
            named!(
                "mono on envelope 1 with a slow attack, a second note over the first",
                vec![
                    ("Mono", 1.0f32),
                    ("VCA source", 0.0f32),
                    ("Env1 attack", 0.5f32),
                ],
                "pat:overlap"
            );
            // Saturation post moves the saturation after the EQ, chorus, delay and reverb: heard with those on
            named!(
                "the saturation on and driven",
                vec![("Saturation on", 1.0f32), ("Saturation", 1.0f32)]
            );
            named!(
                "the saturation on and driven, the reverb and chorus on",
                vec![
                    ("Saturation on", 1.0f32),
                    ("Saturation", 1.0f32),
                    ("Reverb on", 1.0f32),
                    ("Hyper chorus on", 1.0f32),
                ],
                "pat:long"
            );
            named!(
                "the saturation on and driven, high notes",
                vec![("Saturation on", 1.0f32), ("Saturation", 1.0f32)],
                "pat:high"
            );
            named!(
                "the amplifier on envelope 1, snapping",
                vec![
                    ("VCA source", 0.0f32),
                    ("Env1 attack", 0.0f32),
                    ("Env1 release", 0.0f32),
                ],
                "pat:gap"
            );
            named!("the high-pass up", vec![("High-pass", 1.0f32)]);
        }
        InstrumentKind::Sytrus => {
            // the modulation matrix (round 172a): FL's Default patch sends only operator 1 out; an operator's pan is heard
            // with it sent out, a filter's cells with an operator fed into it and the filter sent out
            for o in 3..=6 {
                named!(
                    format!("operator {o} sent out"),
                    nsv(vec![(format!("Op {o} out"), 256.0f32)])
                );
            }
            for f in 1..=3 {
                let n = format!("filter {f}");
                named!(
                    format!("operator 1 through {n}, sent out"),
                    nsv(vec![
                        (format!("FM op 1 to {n}"), 256.0f32),
                        (format!("Filter {f} out"), 256.0f32),
                    ])
                );
                named!(
                    format!("operator 2 through {n}, sent out"),
                    nsv(vec![
                        (format!("FM op 2 to {n}"), 256.0f32),
                        ("Op 2 out".to_string(), 256.0f32),
                        (format!("Filter {f} out"), 256.0f32),
                    ])
                );
                named!(
                    format!("operator 1 through {n}, sent out and to the FX"),
                    nsv(vec![
                        (format!("FM op 1 to {n}"), 256.0f32),
                        (format!("Filter {f} out"), 256.0f32),
                        (format!("Filter {f} FX"), 256.0f32),
                    ])
                );
            }
        }
        InstrumentKind::Poizone => {
            // PoiZone's Bend range and MW amount / destination act through its own wheels (params 158 / 157, round 173d)
            named!(
                "PoiZone's wheels up",
                vec![("Mod wheel", 1.0f32), ("Pitch bend", 1.0f32)]
            );
        }
        InstrumentKind::Granulizer => {
            // Tempo locked needs the sample's length in beats (an acid sample's beats or the channel's Time stretch
            // beats, Granulizer.cpp hostBeats); the measured sample has neither, so the lock has nothing to follow
            b.out.push(Hint {
                note: "the sample's length set to 4 beats (Channel settings, Time)".to_string(),
                pattern: "pat:bpm".to_string(),
                apply: Some(Arc::new(|d: &mut ChannelDef| {
                    d.sampler.stretch_beats = 4.0;
                })),
                ..Default::default()
            });
        }
        InstrumentKind::Morphine => {
            // a noise sample loaded (its name in the state and its file in the channel, as FL's Noise browser does):
            // the measured preset has none, so the noise section (mix, pan, mute, velocity) is silent without it
            let factory = morphine_factory_data.map(|s| s.to_string());
            b.out.push(Hint {
                note: "a noise sample loaded (Ambient Hit 1.wav)".to_string(),
                apply: Some(Arc::new(move |d: &mut ChannelDef| {
                    let a0 = lynx_dsp_b::morphine::param_offset(d.plugin_state.as_slice(), 0); // (global A[0] = block byte 4, the name at 172)
                    let name = "Ambient Hit 1.wav";
                    let Some(factory) = &factory else { return };
                    if a0 < 0 || (a0 as usize) - 4 + 172 + 1024 > d.plugin_state.len() {
                        return;
                    }
                    let at = (a0 as usize) - 4 + 172;
                    let st = d.plugin_state.edit();
                    for x in &mut st[at..at + 1024] {
                        *x = 0;
                    }
                    st[at..at + name.len()].copy_from_slice(name.as_bytes());
                    d.sample_path =
                        format!("{factory}/Plugins/Fruity/Generators/Morphine/Noise Samples/{name}");
                })),
                ..Default::default()
            });
        }
        InstrumentKind::PocketSuperSaw => {
            // (round 190cm) FLM's defaults leave most sections off: one oscillator (no stack to detune or spread), no
            // pulse, no SuperSync, the filter wide open with its envelope at 0, sustains at full, no slide time, the
            // LFO, arpeggiator, delay and mod wheel at 0 (PocketSuperSaw.cpp, docs/analise/REA_rodada190by.md §2…3)
            named!("pulse mode on", vec![("Osc pulse mode", 1.0f32)]);
            named!("a stack of 12 oscillators", vec![("Osc unison", 1.0f32)]);
            named!(
                "a stack of 12 oscillators restarting their phases",
                vec![("Osc unison", 1.0f32), ("Osc re-trig phases", 1.0f32)]
            );
            named!(
                "SuperSync on, its envelope at full amount decaying into a release",
                vec![
                    ("SuperSync mode", 1.0f32),
                    ("Osc sync", 0.2f32),
                    ("Osc sync EG amount", 1.0f32),
                    ("Osc sync decay", 0.4f32),
                    ("Osc sync sustain", 0.3f32),
                    ("Level EG release", 0.6f32),
                ]
            );
            named!(
                "the filter closed to 30 %, its envelope at full amount decaying into a release",
                vec![
                    ("Filter cutoff", 0.3f32),
                    ("Filter EG amount", 1.0f32),
                    ("Filter EG decay", 0.4f32),
                    ("Filter EG sustain", 0.2f32),
                    ("Level EG release", 0.6f32),
                ]
            );
            named!(
                "the level envelope's sustain at 30 %",
                vec![("Level EG sustain", 0.3f32)]
            );
            // (Slide held mode: heard on a note played after the last one was let go, pat:gap; Static: on any glide)
            named!("a slide time of 160 ms", vec![("Slide time", 0.8f32)]);
            named!(
                "the LFO at full amount and 4 Hz, the filter half closed",
                vec![
                    ("LFO amount", 1.0f32),
                    ("LFO rate", 0.8f32),
                    ("Filter cutoff", 0.5f32),
                ]
            );
            named!(
                "the LFO at full amount and tempo-synced, the filter half closed",
                vec![
                    ("LFO amount", 1.0f32),
                    ("LFO mode", 1.0f32),
                    ("Filter cutoff", 0.5f32),
                ]
            );
            // (Arp range: heard on one key alone, pat:one, whose second step is the octave above)
            named!("the arpeggiator going up", vec![("Arp mode", 0.3f32)]);
            named!("the delay mixed in", vec![("Delay mix", 0.7f32)]);
            named!(
                "the mod wheel at full on a negative amount",
                vec![("Mod wheel amount", 0.25f32)],
                "pat:mod"
            );
        }
        InstrumentKind::Tetra => {
            // (round 190ix) Tetra's new channel plays operator A alone (B…D off, at the −70 dB floor), with the LFO, the pitch
            // envelope and the filter off and every envelope a click attack onto a full sustain (core/FmSynth.cpp defaults):
            // a section's controls are heard with it on. Operator's laws keep some of them context-bound: an operator's
            // feedback acts only where nothing modulates it, a fixed frequency only with Fixed on, a loop time / repeat
            // only in its loop mode, a band-pass circuit only on a band / notch / morph filter.
            const OPS: [&str; 4] = ["A", "B", "C", "D"];
            const ENVS: [&str; 7] = [
                "A Env", "B Env", "C Env", "D Env", "LFO Env", "Pitch Env", "Filter Env",
            ];
            let mut on: Vec<(String, f32)> = Vec::new();
            for o in OPS {
                on.push((format!("{o} On"), 1.0));
                on.push((format!("{o} Level"), 0.5));
            }
            let with = |more: Vec<(&str, f32)>| -> Vec<(String, f32)> {
                let mut v = on.clone();
                for (n, x) in more {
                    v.push((n.to_string(), x));
                }
                v
            };
            // every envelope slow and shaped (levels from a start to a sustain and on to an end), in a loop mode
            let shaped = |loop_mode: f32| -> Vec<(String, f32)> {
                let mut v: Vec<(String, f32)> = Vec::new();
                for e in ENVS {
                    let pitch = e == "Pitch Env";
                    for (what, x) in [
                        (" Attack", 150.0f32),
                        (" Initial", if pitch { 12.0 } else { 0.5 }),
                        (" Decay", 150.0),
                        (" Peak", if pitch { -12.0 } else { 1.0 }),
                        (" Sustain", if pitch { 7.0 } else { 0.3 }),
                        (" Release", 150.0),
                        (" End", if pitch { -7.0 } else { 0.2 }),
                        (" Loop Mode", loop_mode),
                    ] {
                        v.push((format!("{e}{what}"), x));
                    }
                }
                for o in OPS {
                    v.push((format!("{o} Pitch Env On"), 1.0));
                    v.push((format!("{o} LFO On"), 1.0));
                }
                for (n, x) in [
                    ("Pitch Env On", 1.0f32),
                    ("LFO On", 1.0),
                    ("LFO Amount", 0.5),
                    ("Filter On", 1.0),
                    ("Filter Freq", 800.0),
                    ("Filter Env Amount", 36.0),
                    ("LFO Filter On", 1.0),
                ] {
                    v.push((n.to_string(), x));
                }
                with(v.iter().map(|(n, x)| (n.as_str(), *x)).collect())
            };
            named!("every operator on at half level, in a chain", nsv(on.clone()));
            named!(
                "every operator on at half level and heard (algorithm 11)",
                nsv(with(vec![("Algorithm", 10.0f32)]))
            );
            named!(
                "every operator on at half level, at a fixed frequency",
                nsv(with(vec![
                    ("A Fixed", 1.0f32),
                    ("B Fixed", 1.0),
                    ("C Fixed", 1.0),
                    ("D Fixed", 1.0),
                ]))
            );
            named!(
                "every operator on, the chord hit again",
                nsv(with(vec![
                    ("A Phase", 25.0f32),
                    ("B Phase", 25.0),
                    ("C Phase", 25.0),
                    ("D Phase", 25.0),
                ])),
                "pat:retrig"
            );
            named!(
                "every operator on, the LFO at full on each",
                nsv(with(vec![
                    ("LFO On", 1.0f32),
                    ("LFO Amount", 1.0),
                    ("A LFO On", 1.0),
                    ("B LFO On", 1.0),
                    ("C LFO On", 1.0),
                    ("D LFO On", 1.0),
                ]))
            );
            named!(
                "every operator on, the LFO at full on each, tempo-synced",
                nsv(with(vec![
                    ("LFO On", 1.0f32),
                    ("LFO Amount", 1.0),
                    ("LFO Range", 2.0),
                ]))
            );
            named!(
                "every operator on, the LFO at full on each, a note after a gap",
                nsv(with(vec![
                    ("LFO On", 1.0f32),
                    ("LFO Amount", 1.0),
                    ("LFO Rate", 40.0),
                ])),
                "pat:gap"
            );
            named!(
                "the LFO at full on the filter",
                vec![
                    ("LFO On", 1.0f32),
                    ("LFO Amount", 1.0),
                    ("LFO Filter On", 1.0),
                    ("Filter On", 1.0),
                    ("Filter Freq", 1000.0),
                ]
            );
            named!(
                "every operator on, the pitch envelope on each from an octave up",
                nsv(with(vec![
                    ("Pitch Env On", 1.0f32),
                    ("Pitch Env Initial", 12.0),
                    ("Pitch Env Attack", 150.0),
                    ("A Pitch Env On", 1.0),
                    ("B Pitch Env On", 1.0),
                    ("C Pitch Env On", 1.0),
                    ("D Pitch Env On", 1.0),
                ]))
            );
            named!(
                "every section on, every envelope slow and shaped",
                nsv(shaped(0.0))
            );
            named!(
                "every section on, every envelope slow and shaped, looping",
                nsv(shaped(1.0)),
                "pat:long"
            );
            named!(
                "every section on, every envelope slow and shaped, in Beat mode",
                nsv(shaped(2.0)),
                "pat:long"
            );
            named!(
                "the filter on as a band pass",
                vec![
                    ("Filter On", 1.0f32),
                    ("Filter Type", 2.0),
                    ("Filter Freq", 1000.0),
                    ("Filter Res", 0.8),
                ]
            );
            named!(
                "the filter on as a morph filter",
                vec![
                    ("Filter On", 1.0f32),
                    ("Filter Type", 4.0),
                    ("Filter Freq", 1000.0),
                    ("Filter Res", 0.8),
                ]
            );
            named!(
                "the filter on at 1 kHz, its envelope at full",
                vec![
                    ("Filter On", 1.0f32),
                    ("Filter Freq", 1000.0),
                    ("Filter Env Amount", 72.0),
                    ("Filter Env Attack", 150.0),
                ]
            );
            named!(
                "the filter on at 1 kHz, its morph at the high pass",
                vec![
                    ("Filter On", 1.0f32),
                    ("Filter Freq", 1000.0),
                    ("Filter Morph", 0.5),
                ]
            );
            named!(
                "the filter on at 1 kHz, a driven circuit",
                vec![
                    ("Filter On", 1.0f32),
                    ("Filter Freq", 1000.0),
                    ("Filter Circuit", 1.0),
                    ("Filter Res", 0.5),
                ]
            );
            named!(
                "the filter on at 1 kHz with the shaper",
                vec![
                    ("Filter On", 1.0f32),
                    ("Filter Freq", 1000.0),
                    ("Shaper", 1.0),
                    ("Shaper Drive", 12.0),
                ]
            );
            named!(
                "glide on, a legato second note",
                vec![("Glide", 1.0f32)],
                "pat:mono"
            );
            {
                // the user wave (no editor knob: the wave editor's 64 partials) as a saw, heard where an operator picks it
                named!("every operator on, its user wave a saw", nsv(on.clone()));
                b.apply_last(Arc::new(|d: &mut ChannelDef| {
                    if (d.model_params.len() as i32) < FM_STATE_SIZE {
                        let def = tetra_defaults();
                        let have = d.model_params.len();
                        d.model_params.resize(FM_STATE_SIZE as usize, 0.0);
                        d.model_params[have..FM_STATE_SIZE as usize]
                            .copy_from_slice(&def[have..]);
                    }
                    for k in 0..FM_OP_COUNT {
                        for i in 0..FM_HARMONICS {
                            let at = (FM_HARMONICS_BASE + k * FM_HARMONICS + i) as usize;
                            d.model_params[at] = 1.0 / (i + 1) as f32;
                        }
                    }
                }));
            }
        }
        InstrumentKind::Helix => {
            use lynx_core_g::wavetable as wt;
            // (rollup 0.1.30, round 190jk) Helix's new channel is Live's default Wavetable (core/WavetableSynth.cpp
            // defaults): oscillator 1 alone through filter 1 wide open, the sub and filter 2 off, an empty matrix apart from
            // the MIDI rows, so envelopes 2 / 3 and the LFOs move nothing until a matrix cell routes them; the effects'
            // modes are heard with their amounts up, a band-pass circuit on a band pass, Morph on the morph type, Drive on
            // a driven circuit, Unison's voices / amount with a unison mode, Glide on a Mono voice's legato note
            fn routed(cells: Vec<(i32, f32)>) -> Arc<dyn Fn(&mut ChannelDef) + Send + Sync> {
                Arc::new(move |d: &mut ChannelDef| {
                    helix_grow(d);
                    for (cell, v) in &cells {
                        d.model_params[*cell as usize] = *v;
                    }
                })
            }
            named!(
                "oscillator 2 on, a fifth up",
                vec![
                    ("Osc 2 On", 1.0f32),
                    ("Osc 2 Transpose", 7.0),
                    ("Osc 2 Gain", 0.7),
                ]
            );
            named!(
                "both oscillators' effects at half, oscillator 2 on",
                vec![
                    ("Osc 1 Effect 1", 0.5f32),
                    ("Osc 1 Effect 2", 0.5),
                    ("Osc 2 On", 1.0),
                    ("Osc 2 Effect Mode", 3.0),
                    ("Osc 2 Effect 1", 0.5),
                    ("Osc 2 Effect 2", 0.5),
                ]
            );
            named!(
                "the sub on",
                vec![
                    ("Sub On", 1.0f32),
                    ("Sub Gain", 0.8),
                    ("Sub Tone", 0.5),
                ]
            );
            for k in 1..=2 {
                let f = format!("Filter {k}");
                let at1k: Vec<(String, f32)> = vec![
                    (format!("{f} On"), 1.0),
                    (format!("{f} Freq"), 1000.0),
                    (format!("{f} Res"), 0.8),
                ];
                let plus = |more: Vec<(String, f32)>| -> Vec<(String, f32)> {
                    let mut v = at1k.clone();
                    v.extend(more);
                    v
                };
                named!(
                    format!("filter {k} on at 1 kHz, resonant"),
                    nsv(at1k.clone())
                );
                named!(
                    format!("filter {k} on at 1 kHz as a morph filter"),
                    nsv(plus(vec![(format!("{f} Type"), 4.0)]))
                );
                named!(
                    format!("filter {k} on at 1 kHz as a band pass"),
                    nsv(plus(vec![(format!("{f} Type"), 2.0)]))
                );
                named!(
                    format!("filter {k} on at 1 kHz, a driven circuit"),
                    nsv(plus(vec![
                        (format!("{f} Circuit"), 1.0),
                        (format!("{f} Drive"), 12.0),
                    ]))
                );
            }
            named!(
                "both filters on at 1 kHz, filter 2 a high pass",
                vec![
                    ("Filter 1 Freq", 1000.0f32),
                    ("Filter 1 Res", 0.8),
                    ("Filter 2 On", 1.0),
                    ("Filter 2 Type", 1.0),
                    ("Filter 2 Freq", 1000.0),
                    ("Filter 2 Res", 0.8),
                ]
            );
            // envelopes 2 and 3 slow and shaped, routed to oscillator 1's pitch and filter 1 (at 1 kHz); looping on held notes
            for k in 2..=3 {
                let e = format!("Env {k}");
                let source = if k == 2 { wt::src::ENV2 } else { wt::src::ENV3 };
                let shaped: Vec<(String, f32)> = vec![
                    (format!("{e} Attack"), 0.15),
                    (format!("{e} Decay"), 0.15),
                    (format!("{e} Release"), 0.2),
                    (format!("{e} Sustain"), 0.3),
                    (format!("{e} Initial"), 0.2),
                    (format!("{e} Final"), 0.5),
                    ("Filter 1 Freq".to_string(), 1000.0),
                    ("Filter 1 Res".to_string(), 0.5),
                ];
                let cells = routed(vec![
                    (wt::matrix_index(wt::tgt::OSC_PITCH, source), 0.3),
                    (wt::matrix_index(wt::tgt::FILTER_FREQ, source), 0.5),
                ]);
                named!(
                    format!("{e} slow and shaped, on oscillator 1's pitch and filter 1"),
                    nsv(shaped.clone())
                );
                b.apply_last(cells.clone());
                let mut looping = shaped;
                looping.push((format!("{e} Loop Mode"), 2.0));
                named!(
                    format!("{e} slow and shaped, on oscillator 1's pitch and filter 1, looping"),
                    nsv(looping),
                    "pat:long"
                );
                b.apply_last(cells);
            }
            // the LFOs on oscillator 1's pitch and filter 1: free at 4 Hz, tempo-synced, after a gap
            for k in 1..=2 {
                let l = format!("LFO {k}");
                let source = if k == 1 { wt::src::LFO1 } else { wt::src::LFO2 };
                let cells = routed(vec![
                    (wt::matrix_index(wt::tgt::OSC_PITCH, source), 0.3),
                    (wt::matrix_index(wt::tgt::FILTER_FREQ, source), 0.5),
                ]);
                let at4: Vec<(String, f32)> = vec![
                    (format!("{l} Rate"), 4.0),
                    (format!("{l} Attack"), 0.0),
                    ("Filter 1 Freq".to_string(), 1000.0),
                ];
                named!(
                    format!("{l} at 4 Hz on oscillator 1's pitch and filter 1"),
                    nsv(at4.clone())
                );
                b.apply_last(cells.clone());
                named!(
                    format!("{l} tempo-synced on oscillator 1's pitch and filter 1"),
                    nsv(vec![
                        (format!("{l} Sync"), 1.0),
                        ("Filter 1 Freq".to_string(), 1000.0),
                    ])
                );
                b.apply_last(cells.clone());
                named!(
                    format!("{l} at 4 Hz on oscillator 1's pitch, a note after a gap"),
                    nsv(at4),
                    "pat:gap"
                );
                b.apply_last(cells.clone());
                named!(
                    format!("{l} at 4 Hz on oscillator 1's pitch, its attack slow"),
                    nsv(vec![(format!("{l} Rate"), 4.0), (format!("{l} Attack"), 0.3)])
                );
                b.apply_last(cells);
            }
            named!(
                "unison on (Classic)",
                vec![("Unison Mode", 1.0f32), ("Unison Amount", 0.5)]
            );
            named!(
                "mono, a legato second note",
                vec![("Poly", 0.0f32), ("Glide", 0.3)],
                "pat:mono"
            );
            named!(
                "the amp envelope shaped, held long",
                vec![
                    ("Amp Decay", 0.15f32),
                    ("Amp Sustain", 0.3),
                    ("Amp Loop Mode", 2.0),
                ],
                "pat:long"
            );
            // (round 190mi) Helix+: a second warp needs its amount (and a mode), noise its switch, Unison+ a unison mode,
            // the macros and drawn LFOs a matrix cell, the effects' knobs their effect on
            named!(
                "Helix+: both second warps Bend + at half, oscillator 2 on",
                vec![
                    ("Osc 1 Warp 2", wt::warp::BEND_PLUS as f32),
                    ("Osc 1 Warp 2 Amount", 0.5),
                    ("Osc 2 On", 1.0),
                    ("Osc 2 Gain", 0.7),
                    ("Osc 2 Warp 2", wt::warp::BEND_PLUS as f32),
                    ("Osc 2 Warp 2 Amount", 0.5),
                ]
            );
            named!(
                "Helix+: noise on, darker",
                vec![
                    ("Noise On", 1.0f32),
                    ("Noise Level", 0.5),
                    ("Noise Color", 0.3),
                ]
            );
            named!(
                "Helix+: unison Classic, 6 voices",
                vec![
                    ("Unison Mode", 1.0f32),
                    ("Unison Amount", 0.5),
                    ("Unison Voices", 6.0),
                ]
            );
            named!(
                "Helix+: filter 2 on at 1 kHz, resonant",
                vec![
                    ("Filter 2 On", 1.0f32),
                    ("Filter 2 Freq", 1000.0),
                    ("Filter 2 Res", 0.8),
                ]
            );
            named!("Helix+: the four macros on oscillator 1's pitch", vec![("Filter 1 Freq", 1000.0f32)]);
            b.apply_last(routed(vec![
                (wt::cell_index(wt::tgt::OSC_PITCH, wt::src::MACRO1), 0.2),
                (wt::cell_index(wt::tgt::OSC_PITCH, wt::src::MACRO1 + 1), 0.3),
                (wt::cell_index(wt::tgt::OSC_PITCH, wt::src::MACRO1 + 2), 0.4),
                (wt::cell_index(wt::tgt::OSC_PITCH, wt::src::MACRO1 + 3), 0.5),
            ]));
            for k in 1..=2 {
                let l = format!("LFO {k}");
                named!(
                    format!("Helix+: {l} at 4 Hz on oscillator 1's pitch"),
                    nsv(vec![(format!("{l} Rate"), 4.0), (format!("{l} Attack"), 0.0)])
                );
                b.apply_last(routed(vec![(
                    wt::matrix_index(wt::tgt::OSC_PITCH, if k == 1 { wt::src::LFO1 } else { wt::src::LFO2 }),
                    0.3,
                )]));
            }
            named!(
                "Helix+: distortion on",
                vec![
                    ("Distortion On", 1.0f32),
                    ("Distortion Drive", 0.5),
                    ("Distortion Mix", 0.7),
                ]
            );
            named!("Helix+: chorus on", vec![("Chorus On", 1.0f32)]);
            named!(
                "Helix+: delay on",
                vec![
                    ("Delay On", 1.0f32),
                    ("Delay Time", 3.0),
                    ("Delay Mix", 0.5),
                ]
            );
            named!("Helix+: reverb on", vec![("Reverb On", 1.0f32)]);
            // (round 190ml) Helix+ 2: oscillator 3 and the sample need switching on (the sample a sample in the channel's
            // data), their effects / second warps an amount and a mode, macros 5…8 and the chaos sources a matrix cell, the
            // shifter / EQ / multiband their switch (the EQ its bands away from 0 dB)
            named!(
                "Helix+ 2: oscillator 3 on, a fifth up",
                vec![
                    ("Osc 3 On", 1.0f32),
                    ("Osc 3 Gain", 0.7),
                    ("Osc 3 Transpose", 7.0),
                ]
            );
            named!(
                "Helix+ 2: oscillator 3's effect at half",
                vec![
                    ("Osc 3 On", 1.0f32),
                    ("Osc 3 Gain", 0.7),
                    ("Osc 3 Effect Mode", 3.0),
                    ("Osc 3 Effect 1", 0.5),
                    ("Osc 3 Effect 2", 0.5),
                ]
            );
            named!(
                "Helix+ 2: oscillator 3's second warp Bend + at half",
                vec![
                    ("Osc 3 On", 1.0f32),
                    ("Osc 3 Gain", 0.7),
                    ("Osc 3 Warp 2", wt::warp::BEND_PLUS as f32),
                    ("Osc 3 Warp 2 Amount", 0.5),
                ]
            );
            named!("Helix+ 2: the sample on (a falling tone)", vec![("Sample On", 1.0f32)]);
            b.apply_last(Arc::new(helix_with_sample));
            named!(
                "Helix+ 2: the sample's second warp Sync at half",
                vec![
                    ("Sample On", 1.0f32),
                    ("Sample Warp 2", wt::warp::SYNC as f32),
                    ("Sample Warp 2 Amount", 0.5),
                ]
            );
            b.apply_last(Arc::new(helix_with_sample));
            named!(
                "Helix+ 2: macros 5 to 8 on oscillator 1's pitch",
                vec![("Filter 1 Freq", 1000.0f32)]
            );
            b.apply_last(routed(vec![
                (wt::cell_index(wt::tgt::OSC_PITCH, wt::src::MACRO1 + 4), 0.2),
                (wt::cell_index(wt::tgt::OSC_PITCH, wt::src::MACRO1 + 5), 0.3),
                (wt::cell_index(wt::tgt::OSC_PITCH, wt::src::MACRO1 + 6), 0.4),
                (wt::cell_index(wt::tgt::OSC_PITCH, wt::src::MACRO1 + 7), 0.5),
            ]));
            for k in 1..=wt::CHAOS_COUNT {
                let c = format!("Chaos {k}");
                named!(
                    format!("Helix+ 2: {c} at 4 Hz on oscillator 1's pitch"),
                    nsv(vec![(format!("{c} Rate"), 4.0), (format!("{c} Amount"), 1.0)])
                );
                b.apply_last(routed(vec![(
                    wt::cell_index(wt::tgt::OSC_PITCH, wt::src::CHAOS1 + k - 1),
                    0.3,
                )]));
            }
            named!(
                "Helix+ 2: the shifter on",
                vec![
                    ("Shift On", 1.0f32),
                    ("Shift", 0.3),
                    ("Shift Mix", 1.0),
                ]
            );
            named!(
                "Helix+ 2: the EQ on, its bands moved",
                vec![
                    ("EQ On", 1.0f32),
                    ("EQ Low", 6.0),
                    ("EQ Mid", -6.0),
                    ("EQ High", 6.0),
                ]
            );
            named!("Helix+ 2: the multiband on", vec![("Multiband On", 1.0f32)]);
            // (round 190mt) Helix round 3: the granular and spectral oscillators need switching on and a sample in the
            // channel's data (the spectral one a rich one, its band narrowed and few partials, so Band, Width and Partials
            // are heard); Clean a rich sample played an octave up
            named!("Helix 3: the grains on (a falling tone)", vec![("Grain On", 1.0f32)]);
            b.apply_last(Arc::new(helix_with_sample));
            named!(
                "Helix 3: the spectral oscillator on (a rich falling tone), a band of four partials",
                vec![
                    ("Spectral On", 1.0f32),
                    ("Spectral Width", 2.0),
                    ("Spectral Partials", 4.0),
                ]
            );
            b.apply_last(Arc::new(helix_with_rich));
            named!(
                "Helix 3: the sample on an octave up (a rich falling tone)",
                vec![("Sample On", 1.0f32), ("Sample Transpose", 12.0)]
            );
            b.apply_last(Arc::new(helix_with_rich));
            // (round 190oc) Helix round 4: the granular / spectral oscillators' unison needs them on and voices to detune and
            // spread; reverse grains need the grains on
            named!(
                "Helix 4: the grains on, five unison voices (a falling tone)",
                vec![("Grain On", 1.0f32), ("Grain Unison", 5.0)]
            );
            b.apply_last(Arc::new(helix_with_sample));
            named!(
                "Helix 4: the spectral oscillator on, four unison voices (a rich falling tone)",
                vec![("Spectral On", 1.0f32), ("Spectral Unison", 4.0)]
            );
            b.apply_last(Arc::new(helix_with_rich));
        }
        InstrumentKind::Braid => {
            // (rollup 0.1.30 step 7, round 190lc) Braid's new channel is Live's default Meld (core/BraidParams.cpp): both
            // engines Basic Shapes as a sine (Shape 0, so Tone has nothing to colour), filters wide open, amp sustain at
            // full (Decay / its slope / Loop unheard), and a matrix that routes only the bend, MPE pitch, velocity and the
            // voice spread, so each engine's mod envelope, LFO 1 (with its two FX) and LFO 2 move nothing until a matrix
            // cell routes them; glide wants a glide time and a mono legato note, Legato a mono patch, Link Envelopes an
            // engine B whose own amp envelope differs, Osc Reset a chord hit again while it sounds
            fn routed(cells: Vec<(i32, f32)>) -> Arc<dyn Fn(&mut ChannelDef) + Send + Sync> {
                Arc::new(move |d: &mut ChannelDef| {
                    if (d.model_params.len() as i32) < BRAID_STATE_SIZE as i32 {
                        let def: Vec<f32> = lynx_formats::als_devices::braid_defaults()
                            .iter()
                            .map(|v| *v as f32)
                            .collect();
                        let have = d.model_params.len();
                        d.model_params.resize(BRAID_STATE_SIZE, 0.0);
                        d.model_params[have..].copy_from_slice(&def[have..]);
                    }
                    for (cell, v) in &cells {
                        d.model_params[*cell as usize] = *v;
                    }
                })
            }
            // Braid.h: modulation targets (per engine: detune 0, pitch 1, …, filterFreq 5, filterMacro1 6; `perEngine` 25)
            // and sources (aAmpEnv 0, aModEnv 1, aLfo1 2, aLfo1Fx 3, aLfo2 4, then B's five).
            const T_PITCH: i32 = 1;
            const T_FILTER_FREQ: i32 = 5;
            const T_FILTER_MACRO1: i32 = 6;
            const T_DETUNE: i32 = 0;
            const PER_ENGINE: i32 = 25;
            let braid_matrix = |target: i32, source: i32| -> i32 {
                lynx_formats::als_devices::braid_matrix_index(target as usize, source as usize) as i32
            };
            for k in 0..2 {
                let e = if k == 0 { "A " } else { "B " };
                let t = k * PER_ENGINE;
                let (mod_env, lfo1, lfo1_fx, lfo2) = if k == 0 { (1, 2, 3, 4) } else { (6, 7, 8, 9) };
                // (Basic Shapes' second macro is the pulse width: heard near the square end of Shape)
                named!(
                    format!("{e}shaped near a square, its filter at 1 kHz"),
                    nsv(vec![
                        (format!("{e}Osc Macro 1"), 0.9f32),
                        (format!("{e}Filter Freq"), 1000.0),
                        (format!("{e}Filter Macro 1"), 0.5),
                    ])
                );
                // (a mono, non-legato voice restarts on the same voice: its phase reset is heard)
                named!(
                    format!("{e}shaped as a saw, mono, not legato, the chord hit again"),
                    nsv(vec![
                        (format!("{e}Osc Macro 1"), 0.6f32),
                        ("Poly".to_string(), 0.0),
                        ("Legato".to_string(), 0.0),
                    ]),
                    "pat:retrig"
                );
                let amp: Vec<(String, f32)> = vec![
                    (format!("{e}Amp Decay"), 0.4),
                    (format!("{e}Amp Sustain"), 0.3),
                    (format!("{e}Amp Attack"), 0.05),
                ];
                named!(format!("{e}amp envelope decaying to 0.3"), nsv(amp.clone()));
                let mut amp_loop = amp;
                amp_loop.push((format!("{e}Amp Loop"), 1.0));
                named!(
                    format!("{e}amp envelope decaying to 0.3, held long"),
                    nsv(amp_loop),
                    "pat:long"
                );
                // the mod envelope slow and shaped, on the engine's filter (at 1 kHz) and pitch
                let modv: Vec<(String, f32)> = vec![
                    (format!("{e}Filter Freq"), 1000.0),
                    (format!("{e}Mod Attack"), 0.15),
                    (format!("{e}Mod Decay"), 0.3),
                    (format!("{e}Mod Release"), 0.3),
                    (format!("{e}Mod Initial"), 0.1),
                    (format!("{e}Mod Peak"), 1.0),
                    (format!("{e}Mod Sustain"), 0.3),
                    (format!("{e}Mod Final"), 0.2),
                ];
                let mod_cells = routed(vec![
                    (braid_matrix(t + T_FILTER_FREQ, mod_env), 0.6),
                    (braid_matrix(t + T_PITCH, mod_env), 0.3),
                ]);
                named!(
                    format!("{e}mod envelope slow and shaped, on its filter and pitch"),
                    nsv(modv.clone())
                );
                b.apply_last(mod_cells.clone());
                let mut mod_loop = modv;
                mod_loop.push((format!("{e}Mod Loop"), 1.0));
                named!(
                    format!("{e}mod envelope slow and shaped, on its filter and pitch, looping"),
                    nsv(mod_loop),
                    "pat:long"
                );
                b.apply_last(mod_cells);
                // LFO 1 (and its FX output) and LFO 2 on the engine's filter and pitch: free at 4 Hz, tempo-synced, after a gap
                let lfo_cells = routed(vec![
                    (braid_matrix(t + T_FILTER_FREQ, lfo1), 0.5),
                    (braid_matrix(t + T_PITCH, lfo1_fx), 0.3),
                    (braid_matrix(t + T_DETUNE, lfo2), 0.8),
                    (braid_matrix(t + T_FILTER_MACRO1, lfo2), 0.5),
                ]);
                // (LFO 1 near a square, so its pulse width counts; its second FX a ramp up instead of the neutral Bipolar;
                // LFO 2 retriggered, so its phase counts after a gap; the free rates off the synced ones' 4 Hz at 120 BPM)
                let lfos: Vec<(String, f32)> = vec![
                    (format!("{e}Filter Freq"), 1000.0),
                    (format!("{e}Filter Macro 1"), 0.4),
                    (format!("{e}LFO 1 Rate"), 3.0),
                    (format!("{e}LFO 1 Macro 1"), 0.9),
                    (format!("{e}LFO 1 FX 1 Macro"), 0.5),
                    (format!("{e}LFO 1 FX 2"), 15.0),
                    (format!("{e}LFO 1 FX 2 Macro"), 0.5),
                    (format!("{e}LFO 2 Rate"), 3.0),
                    (format!("{e}LFO 2 Retrigger"), 1.0),
                ];
                named!(
                    format!("{e}LFO 1 / its FX / LFO 2 at 4 Hz on its filter and pitch"),
                    nsv(lfos.clone())
                );
                b.apply_last(lfo_cells.clone());
                let mut synced = lfos.clone();
                synced.push((format!("{e}LFO 1 Sync"), 1.0));
                synced.push((format!("{e}LFO 2 Sync"), 1.0));
                named!(
                    format!("{e}LFO 1 / its FX / LFO 2 tempo-synced on its filter and pitch"),
                    nsv(synced)
                );
                b.apply_last(lfo_cells.clone());
                named!(
                    format!("{e}LFO 1 / its FX / LFO 2 at 4 Hz on its filter and pitch, a note after a gap"),
                    nsv(lfos),
                    "pat:gap"
                );
                b.apply_last(lfo_cells);
                named!(
                    format!("{e}glide over a legato second note"),
                    nsv(vec![
                        ("Poly".to_string(), 0.0),
                        (format!("{e}Glide Time"), 0.3),
                    ]),
                    "pat:mono"
                );
            }
            named!(
                "mono, a second note over the first, a slow attack",
                vec![
                    ("Poly", 0.0f32),
                    ("A Amp Attack", 0.2),
                    ("B Amp Attack", 0.2),
                ],
                "pat:mono"
            );
            named!(
                "engine B's own amp envelope slow",
                vec![
                    ("B Amp Attack", 0.5f32),
                    ("B Amp Sustain", 0.3),
                    ("B Amp Decay", 0.3),
                ]
            );
        }
        _ => {}
    }
    b.out
}

// --- Tetra defaults (`core/FmSynth.cpp` fm::defaults, as f32 like tetraDefaults) ---------------------

const FM_OP_COUNT: i32 = 4;
const FM_HARMONICS: i32 = 64;
const FM_ENV_COUNT: i32 = 14;
const FM_OP_STRIDE: i32 = 15 + FM_ENV_COUNT;
const FM_GLOBAL_BASE: i32 = FM_OP_COUNT * FM_OP_STRIDE;
const FM_PARAM_COUNT: i32 = FM_GLOBAL_BASE + 80;
const FM_HARMONICS_BASE: i32 = FM_PARAM_COUNT;
const FM_STATE_SIZE: i32 = FM_HARMONICS_BASE + FM_OP_COUNT * FM_HARMONICS;
const FM_FLOOR_LEVEL: f64 = 0.00031622799; // Operator's −70 dB floor (its "off" level)

fn tetra_defaults() -> Vec<f32> {
    // g:: indices (FmSynth.h): algorithm = globalBase, then the globals in order.
    let g = FM_GLOBAL_BASE;
    let (algorithm, volume, tone, voices, retrigger, glide_time) = (g, g + 1, g + 4, g + 6, g + 7, g + 9);
    let lfo_rate = g + 14;
    let lfo_synced = g + 15;
    let lfo_retrig = g + 16;
    let lfo_amount = g + 17;
    let lfo_amount_a = g + 18;
    let lfo_env = g + 20;
    let penv_on = lfo_env + FM_ENV_COUNT;
    let penv_amount_a = penv_on + 1;
    let penv_amount = penv_on + 2;
    let penv = penv_on + 3;
    let filter_on = penv + FM_ENV_COUNT;
    let filter_type = filter_on + 1;
    let filter_slope = filter_on + 2;
    let filter_freq = filter_on + 5;
    let filter_vel = filter_on + 9;
    let filter_env = filter_on + 12;
    let shaper_mix = filter_env + FM_ENV_COUNT + 2;
    debug_assert_eq!(shaper_mix + 1, FM_PARAM_COUNT);

    let mut v = vec![0.0f64; FM_STATE_SIZE as usize];
    let set_env = |v: &mut Vec<f64>, base: i32, a: f64, dc: f64, s: f64, r: f64| {
        // env:: attack 0, initial 1, attackSlope 2, decay 3, peak 4, decaySlope 5, sustain 6,
        // release 7, end 8, releaseSlope 9, loopMode 10, loopTime 11, repeat 12, timeVel 13
        let at = |i: i32| (base + i) as usize;
        v[at(0)] = a;
        v[at(1)] = FM_FLOOR_LEVEL;
        v[at(2)] = 0.0;
        v[at(3)] = dc;
        v[at(4)] = 1.0;
        v[at(5)] = 1.0;
        v[at(6)] = s;
        v[at(7)] = r;
        v[at(8)] = FM_FLOOR_LEVEL;
        v[at(9)] = 1.0;
        v[at(10)] = 0.0;
        v[at(11)] = 100.0;
        v[at(12)] = 3.0;
        v[at(13)] = 0.0;
    };
    for k in 0..FM_OP_COUNT {
        let base = k * FM_OP_STRIDE;
        // op:: on 0, level 1, coarse 3, fixedFreq 6, fixedMulti 7, retrig 10, velScale 11, lfoOn 13, envBase 15
        v[(base + 0) as usize] = if k == 0 { 1.0 } else { 0.0 };
        v[(base + 1) as usize] = if k == 0 { 1.0 } else { FM_FLOOR_LEVEL };
        v[(base + 3) as usize] = 1.0;
        v[(base + 6) as usize] = 100.0;
        v[(base + 7) as usize] = 4.0;
        v[(base + 10) as usize] = 1.0;
        v[(base + 11) as usize] = 30.0;
        v[(base + 13) as usize] = 1.0;
        set_env(&mut v, base + 15, 0.1, 600.0, 1.0, 50.0);
        v[(FM_HARMONICS_BASE + k * FM_HARMONICS) as usize] = 1.0; // the user wave: a sine
    }
    v[algorithm as usize] = 0.0;
    v[volume as usize] = 0.251188643; // −12 dB
    v[tone as usize] = 0.7;
    v[voices as usize] = 5.0; // 6 voices
    v[retrigger as usize] = 1.0;
    v[glide_time as usize] = 50.0;
    v[lfo_rate as usize] = 64.0;
    v[lfo_synced as usize] = 3.0;
    v[lfo_retrig as usize] = 1.0;
    v[lfo_amount as usize] = 0.25;
    v[lfo_amount_a as usize] = 100.0;
    set_env(&mut v, lfo_env, 0.1, 600.0, 1.0, 50.0);
    v[penv_amount_a as usize] = 100.0;
    v[penv_amount as usize] = 1.0;
    set_env(&mut v, penv, 0.1, 600.0, 0.0, 50.0);
    v[(penv + 1) as usize] = 0.0; // env::initial
    v[(penv + 4) as usize] = 0.0; // env::peak
    v[(penv + 8) as usize] = 0.0; // env::end
    v[filter_type as usize] = 0.0;
    v[filter_slope as usize] = 1.0;
    v[filter_freq as usize] = 4000.0;
    v[filter_vel as usize] = 0.0;
    set_env(&mut v, filter_env, 0.1, 600.0, 0.0, 50.0);
    v[(filter_env + 1) as usize] = 0.0;
    v[(filter_env + 8) as usize] = 0.0;
    v[shaper_mix as usize] = 100.0;
    v.iter().map(|x| *x as f32).collect()
}

// --- Helix apply helpers (`tools/CtlWake.h` withSample / withRich) -------------------------------------

fn helix_grow(d: &mut ChannelDef) {
    use lynx_core_g::wavetable as wt;
    if (d.model_params.len() as i32) < wt::STATE_SIZE {
        let def = wt::helix_defaults();
        let have = d.model_params.len();
        d.model_params.resize(wt::STATE_SIZE as usize, 0.0);
        d.model_params[have..wt::STATE_SIZE as usize].copy_from_slice(&def[have..]);
    }
}

fn helix_with_sample(d: &mut ChannelDef) {
    use lynx_core_g::wavetable as wt;
    helix_grow(d);
    let mut data = wt::HelixUserData::default(); // (a 0.3 s tone with a falling pitch: Start, Loop and the pitch all heard)
    data.sample.rate = 44100.0;
    data.sample.l.resize(13230, 0.0);
    let mut ph = 0.0f64;
    for i in 0..data.sample.l.len() {
        ph += (330.0 - 200.0 * i as f64 / 13230.0) / 44100.0;
        data.sample.l[i] = (0.7 * (2.0 * std::f64::consts::PI * ph).sin()) as f32;
    }
    *d.plugin_state.edit() = wt::encode_user_data(&data);
}

fn helix_with_rich(d: &mut ChannelDef) {
    use lynx_core_g::wavetable as wt;
    helix_grow(d);
    let mut data = wt::HelixUserData::default(); // (0.4 s of a falling tone with 30 harmonics)
    data.sample.rate = 44100.0;
    data.sample.l.resize(17640, 0.0);
    let mut ph = 0.0f64;
    for i in 0..data.sample.l.len() {
        ph += (330.0 - 150.0 * i as f64 / 17640.0) / 44100.0;
        let mut y = 0.0f64;
        for h in 1..=30 {
            y += (2.0 * std::f64::consts::PI * h as f64 * ph).sin() / h as f64;
        }
        data.sample.l[i] = (0.4 * y) as f32;
    }
    *d.plugin_state.edit() = wt::encode_user_data(&data);
}

// --- Transistor Bass program selection (`core/TransistorBass.cpp` transistorBassSelectProgram) --------
// Only `programAt` and the usable verdict are needed, so the parse keeps just those (the C++
// walk, with its Reader's no-advance-on-failure rule).

struct TbReader<'a> {
    b: &'a [u8],
    at: usize,
    ok: bool,
}

impl<'a> TbReader<'a> {
    fn get<T: Copy>(&mut self, size: usize, f: impl Fn(&[u8]) -> T) -> T {
        if self.at + size > self.b.len() {
            self.ok = false;
            return f(&[0u8; 8][..size.min(8)]);
        }
        let v = f(&self.b[self.at..self.at + size]);
        self.at += size;
        v
    }
    fn u32v(&mut self) -> u32 {
        self.get(4, |s| u32::from_le_bytes(s.try_into().unwrap()))
    }
    fn i32v(&mut self) -> i32 {
        self.get(4, |s| i32::from_le_bytes(s.try_into().unwrap()))
    }
    fn u64v(&mut self) -> u64 {
        self.get(8, |s| u64::from_le_bytes(s.try_into().unwrap()))
    }
    fn i16v(&mut self) -> i16 {
        self.get(2, |s| i16::from_le_bytes(s.try_into().unwrap()))
    }
    fn i8v(&mut self) -> i8 {
        self.get(1, |s| s[0] as i8)
    }
    fn u8v(&mut self) -> u8 {
        self.get(1, |s| s[0])
    }
    fn f32v(&mut self) {
        self.get(4, |s| f32::from_le_bytes(s.try_into().unwrap()));
    }
    fn f64v(&mut self) {
        self.get(8, |s| f64::from_le_bytes(s.try_into().unwrap()));
    }
    fn skip_string(&mut self) {
        let n = self.i32v();
        if n < 0 || self.at + n as usize > self.b.len() {
            self.ok = false;
        } else {
            self.at += n as usize;
        }
    }
}

/// The program's offset in a usable Transistor Bass state, or `None` (the C++ `parseState`'s
/// `programAt` with `usable`).
fn transistor_bass_program_at(s: &[u8]) -> Option<usize> {
    let mut r = TbReader { b: s, at: 0, ok: true };
    let wrapper_version = r.u32v(); // the presets carry 1, FL 2026 saves 2; the wrapper refuses > 2
    if wrapper_version < 1 || wrapper_version > 2 {
        return None;
    }
    let (mut engine_at, mut engine_end) = (0usize, 0usize);
    while r.ok && r.at + 12 <= s.len() {
        let id = r.u32v();
        let n = r.u64v();
        if n as usize > s.len() - r.at {
            return None;
        }
        if id == 2 {
            engine_at = r.at;
            engine_end = r.at + n as usize;
        }
        r.at += n as usize;
    }
    if engine_at == 0 {
        return None;
    }
    let mut e = TbReader { b: s, at: engine_at, ok: true };
    e.u32v();
    let n = e.u64v();
    if !e.ok || e.at as u64 + n != engine_end as u64 {
        return None;
    }
    let version = e.i16v();
    if version < 1 || version > 5 {
        return None;
    }
    let program_at = e.at;
    let program = e.i32v();
    let edit_program = e.i32v();
    e.u8v(); // follow
    let mut patch_seq_ok = true;
    for _ in 0..128 {
        e.i16v();
        e.skip_string();
        let sequence = e.i32v();
        let patch = e.i32v();
        e.i32v(); // transpose
        if !(0..128).contains(&patch) || !(0..128).contains(&sequence) {
            patch_seq_ok = false;
        }
    }
    for _ in 0..128 {
        for _ in 0..2 {
            e.skip_string();
            for _ in 0..100 {
                e.f32v();
            }
        }
    }
    for _ in 0..128 {
        let ver = e.i16v();
        e.skip_string();
        e.i16v();
        e.i32v(); // length
        for _ in 0..32 {
            let sv = e.i16v();
            e.i8v(); // slide
            e.i32v(); // note
            e.i8v(); // gate
            e.f64v(); // length
            e.f32v(); // velocity
            if sv == 1 {
                e.i8v(); // accent
            }
        }
        e.f64v(); // bpm
        e.u8v(); // internalBpm
        e.f64v(); // shuffle
        if ver > 0 {
            e.f64v(); // gateLength
        }
    }
    e.i32v(); // sequencerMode
    if version >= 2 {
        e.f32v(); // seqTranspose
        e.i32v();
        e.i32v();
        e.i32v();
    }
    if version >= 3 {
        e.i32v(); // oversampling
    }
    if version >= 5 {
        e.i32v(); // engine
    }
    let usable = e.ok
        && e.at == engine_end
        && (0..128).contains(&program)
        && (0..128).contains(&edit_program)
        && patch_seq_ok;
    usable.then_some(program_at)
}

fn transistor_bass_select_program(state: &mut [u8], program: i32) -> bool {
    let Some(at) = transistor_bass_program_at(state) else {
        return false;
    };
    if !(0..128).contains(&program) || at + 4 > state.len() {
        return false;
    }
    state[at..at + 4].copy_from_slice(&program.to_le_bytes()); // (what FL saves after the note: the program…)
    state[at + 4..at + 8].copy_from_slice(&program.to_le_bytes()); // (…and the edit program that followed it)
    true
}

const BRAID_STATE_SIZE: usize = 124 + 50 * 19;
