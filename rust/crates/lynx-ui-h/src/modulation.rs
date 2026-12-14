//! The channel modulation page: cutoff / pitch envelopes and the four LFOs of the synth or the sampler.
//! Port of `ModEnvelopeEditor`, `LfoEditor` and `ModulationPanel` in `src/ui/ChannelSettings.cpp`.
//!
//! The widgets' rows and the ranges they show are here; drawing them is the host's.

use lynx_core::song::channel::ChannelDef;
use lynx_core::song::values::{ChannelLfo, ModEnvelope, LFO_TARGETS};

pub const MOD_ENVELOPE_PREFERRED_HEIGHT: i32 = 16 + 2 * 62;
pub const LFO_PREFERRED_HEIGHT: i32 = 18 + LFO_TARGETS as i32 * 60;

/// LFO target indices (pan, volume, cutoff, pitch).
pub const LFO_PAN: usize = 0;
pub const LFO_VOLUME: usize = 1;
pub const LFO_CUTOFF: usize = 2;
pub const LFO_PITCH: usize = 3;

pub const LFO_TITLES: [&str; LFO_TARGETS] = ["Pan LFO", "Volume LFO", "Cutoff LFO", "Pitch LFO"];
/// The amount knob's symmetric range (octaves for cutoff, semitones for pitch).
pub const LFO_AMOUNT_RANGES: [f64; LFO_TARGETS] = [1.0, 1.0, 8.0, 24.0];
pub const LFO_AMOUNT_SUFFIX: [&str; LFO_TARGETS] = ["", "", " oct", " st"];
pub const LFO_HEADERS: [&str; 6] = ["Amount", "Period", "Shape", "Delay", "Fade-in", "Unit"];
pub const LFO_SHAPES: [&str; 3] = ["Sine", "Triangle", "Pulse"];
pub const ENVELOPE_HEADERS: [&str; 6] = ["Amount", "Attack", "Hold", "Decay", "Sustain", "Release"];

/// One LFO row as the editor holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LfoRow {
    pub amount: f32,
    pub period: f32,
    pub sync: bool,
    pub shape: i32,
    pub delay: f32,
    pub attack: f32,
    pub global: bool,
}

impl LfoRow {
    pub fn read(l: &ChannelLfo) -> Self {
        Self { amount: l.amount, period: l.period, sync: l.sync, shape: l.shape.clamp(0, 2), delay: l.delay, attack: l.attack, global: l.global }
    }

    /// Writes the row back, keeping the fields the editor does not show.
    pub fn write_into(&self, l: &mut ChannelLfo) {
        l.amount = self.amount;
        l.period = self.period;
        l.sync = self.sync;
        l.shape = self.shape.clamp(0, 2);
        l.delay = self.delay;
        l.attack = self.attack;
        l.global = self.global;
    }
}

/// A combo box's selected id (1-based) as a shape index.
pub fn clamp_shape(selected_id: i32) -> i32 {
    (selected_id - 1).clamp(0, 2)
}

/// The unit the period / delay / fade-in boxes show.
pub fn unit_suffix(sync: bool) -> &'static str {
    if sync { " t" } else { " s" }
}

/// Reads the four rows from a channel.
pub fn read_lfos(lfo: &[ChannelLfo; LFO_TARGETS]) -> [LfoRow; LFO_TARGETS] {
    std::array::from_fn(|i| LfoRow::read(&lfo[i]))
}

/// Writes the four rows into a channel, keeping fields the editor does not show.
pub fn write_lfos(rows: &[LfoRow; LFO_TARGETS], lfo: &mut [ChannelLfo; LFO_TARGETS]) {
    for i in 0..LFO_TARGETS {
        rows[i].write_into(&mut lfo[i]);
    }
}

/// Whether the page edits the synth's or the sampler's modulation.
pub fn edits_synth(def: &ChannelDef) -> bool {
    def.instrument == lynx_core::song::channel::InstrumentKind::Synth
}

/// The C++ `apply()`: the envelopes and LFOs go to the synth or the sampler.
pub fn apply(def: &mut ChannelDef, synth: bool, filter: ModEnvelope, pitch: ModEnvelope, lfo: [ChannelLfo; LFO_TARGETS]) {
    if synth {
        def.synth.filter_env = filter;
        def.synth.pitch_env = pitch;
        def.synth.lfo = lfo;
    } else {
        def.sampler.filter_env = filter;
        def.sampler.pitch_env = pitch;
        def.sampler.lfo = lfo;
    }
}

/// The modulation window's title.
pub fn window_title(channel_name: &str) -> String {
    format!("Modulation - {channel_name}")
}

/// The default rows the editor shows for a channel.
pub fn envelopes(def: &ChannelDef, synth: bool) -> (ModEnvelope, ModEnvelope) {
    if synth { (def.synth.filter_env.clone(), def.synth.pitch_env.clone()) } else { (def.sampler.filter_env.clone(), def.sampler.pitch_env.clone()) }
}

pub fn lfos(def: &ChannelDef, synth: bool) -> [ChannelLfo; LFO_TARGETS] {
    if synth { def.synth.lfo.clone() } else { def.sampler.lfo.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::InstrumentKind;

    #[test]
    fn lfo_row_round_trip_keeps_hidden_fields() {
        let mut l = ChannelLfo::default();
        l.seconds_timing = true;
        l.shape = 9;
        let row = LfoRow::read(&l);
        assert_eq!(row.shape, 2); // clamped for the combo
        let mut back = l.clone();
        row.write_into(&mut back);
        assert_eq!(back.shape, 2);
        assert!(back.seconds_timing); // not shown, not lost
        assert_eq!(back.period, l.period);
    }

    #[test]
    fn shape_and_unit() {
        assert_eq!(clamp_shape(1), 0);
        assert_eq!(clamp_shape(2), 1);
        assert_eq!(clamp_shape(3), 2);
        assert_eq!(clamp_shape(0), 0);
        assert_eq!(clamp_shape(99), 2);
        assert_eq!(unit_suffix(false), " s");
        assert_eq!(unit_suffix(true), " t");
    }

    #[test]
    fn apply_targets_the_synth_or_the_sampler() {
        let mut d = ChannelDef { instrument: InstrumentKind::Synth, ..Default::default() };
        let filter = ModEnvelope { amount: 3.0, ..Default::default() };
        let pitch = ModEnvelope { amount: -12.0, ..Default::default() };
        let mut lfo: [ChannelLfo; LFO_TARGETS] = std::array::from_fn(|_| ChannelLfo::default());
        lfo[LFO_CUTOFF].amount = 2.0;
        apply(&mut d, true, filter.clone(), pitch.clone(), lfo);
        assert_eq!(d.synth.filter_env.amount, 3.0);
        assert_eq!(d.synth.pitch_env.amount, -12.0);
        assert_eq!(d.synth.lfo[LFO_CUTOFF].amount, 2.0);
        assert_eq!(d.sampler.filter_env.amount, 0.0);
        let lfo2: [ChannelLfo; LFO_TARGETS] = std::array::from_fn(|_| ChannelLfo { amount: 1.0, ..Default::default() });
        apply(&mut d, false, filter, pitch, lfo2);
        assert_eq!(d.sampler.lfo[LFO_PAN].amount, 1.0);
        assert_eq!(d.synth.lfo[LFO_CUTOFF].amount, 2.0);
    }

    #[test]
    fn defaults_follow_the_instrument() {
        let mut d = ChannelDef::default();
        d.synth.lfo[LFO_PITCH].amount = 5.0;
        d.sampler.lfo[LFO_PITCH].amount = 7.0;
        assert_eq!(lfos(&d, true)[LFO_PITCH].amount, 5.0);
        assert_eq!(lfos(&d, false)[LFO_PITCH].amount, 7.0);
        assert!(edits_synth(&ChannelDef { instrument: InstrumentKind::Synth, ..Default::default() }));
        assert!(!edits_synth(&ChannelDef { instrument: InstrumentKind::Sampler, ..Default::default() }));
        assert_eq!(window_title("Kick"), "Modulation - Kick");
    }

    #[test]
    fn heights_are_the_forms() {
        assert_eq!(MOD_ENVELOPE_PREFERRED_HEIGHT, 140);
        assert_eq!(LFO_PREFERRED_HEIGHT, 258);
        assert_eq!(LFO_AMOUNT_RANGES.len(), LFO_TARGETS);
    }

    #[test]
    fn rows_read_and_write_the_whole_array() {
        let mut lfo: [ChannelLfo; LFO_TARGETS] = std::array::from_fn(|i| ChannelLfo { amount: i as f32, shape: 9, ..Default::default() });
        lfo[LFO_PITCH].seconds_timing = true;
        let rows = read_lfos(&lfo);
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row.amount, i as f32);
            assert_eq!(row.shape, 2); // clamped for the combo
        }
        let mut back: [ChannelLfo; LFO_TARGETS] = std::array::from_fn(|_| ChannelLfo::default());
        back[LFO_PITCH].seconds_timing = true;
        write_lfos(&rows, &mut back);
        assert_eq!(back[LFO_PAN].amount, 0.0);
        assert_eq!(back[LFO_PITCH].amount, 3.0);
        assert!(back[LFO_PITCH].seconds_timing); // not shown, not lost
        // the envelope getter follows the target too
        let mut d = ChannelDef::default();
        d.synth.filter_env.amount = 1.0;
        d.sampler.filter_env.amount = 2.0;
        assert_eq!(envelopes(&d, true).0.amount, 1.0);
        assert_eq!(envelopes(&d, false).0.amount, 2.0);
    }
}
