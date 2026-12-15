//! The channel modulation page: cutoff / pitch envelopes and the four LFOs of the synth or the sampler.
//! Port of `ModEnvelopeEditor`, `LfoEditor` and `ModulationPanel` in `src/ui/ChannelSettings.cpp`.
//!
//! The widgets' rows and the ranges they show are here; drawing them is the host's.

use lynx_core::song::channel::ChannelDef;
use lynx_core::song::values::{ChannelLfo, ModEnvelope, LFO_TARGETS};
use lynx_platform::window_places::Rect;

pub const MOD_ENVELOPE_PREFERRED_HEIGHT: i32 = 16 + 2 * 62;
pub const LFO_PREFERRED_HEIGHT: i32 = 18 + LFO_TARGETS as i32 * 60;

/// The modulation window's size: a 20 px top, the two pages, a 16 px gap between them.
pub const MODULATION_PANEL_WIDTH: i32 = 660;
pub const MODULATION_PANEL_HEIGHT: i32 = 20 + MOD_ENVELOPE_PREFERRED_HEIGHT + 16 + LFO_PREFERRED_HEIGHT;
pub const MODULATION_MARGIN: i32 = 10;
pub const MODULATION_GAP: i32 = 16;

pub const ENVELOPE_TITLES: [&str; 2] = ["Cutoff env.", "Pitch env."];

/// A knob's range, step and suffix (the C++ `knob()` calls).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnobRange {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub suffix: &'static str,
}

/// The envelope amount: ±10 octaves for the filter, ±48 semitones for the pitch.
pub fn envelope_amount(row: usize) -> KnobRange {
    if row == 0 {
        KnobRange { min: -10.0, max: 10.0, step: 0.01, suffix: " oct" }
    } else {
        KnobRange { min: -48.0, max: 48.0, step: 0.01, suffix: " st" }
    }
}

pub const ENVELOPE_TIME: KnobRange = KnobRange { min: 0.0, max: 10.0, step: 0.001, suffix: " s" };
pub const ENVELOPE_SUSTAIN: KnobRange = KnobRange { min: 0.0, max: 1.0, step: 0.01, suffix: "" };

/// An envelope row's six knobs, in the header's order.
pub fn envelope_knobs(row: usize) -> [KnobRange; 6] {
    let amount = envelope_amount(row);
    [amount, ENVELOPE_TIME, ENVELOPE_TIME, ENVELOPE_TIME, ENVELOPE_SUSTAIN, ENVELOPE_TIME]
}

pub const LFO_PERIOD: KnobRange = KnobRange { min: 0.01, max: 16.0, step: 0.001, suffix: "" };
pub const LFO_DELAY: KnobRange = KnobRange { min: 0.0, max: 8.0, step: 0.001, suffix: "" };
pub const LFO_ATTACK: KnobRange = KnobRange { min: 0.0, max: 8.0, step: 0.001, suffix: "" };

/// A target's amount knob: symmetric, in the target's own unit.
pub fn lfo_amount(target: usize) -> KnobRange {
    let range = LFO_AMOUNT_RANGES[target];
    KnobRange { min: -range, max: range, step: 0.01, suffix: LFO_AMOUNT_SUFFIX[target] }
}

/// The panel's two page places: the envelopes under the top margin, then the LFOs after the gap.
/// Each page keeps its preferred height only while the bounds still have the room (JUCE's
/// `removeFromTop`).
pub fn panel_layout(bounds: Rect) -> (Rect, Rect) {
    let area = Rect::new(
        bounds.x + MODULATION_MARGIN,
        bounds.y + MODULATION_MARGIN,
        (bounds.w - 2 * MODULATION_MARGIN).max(0),
        (bounds.h - 2 * MODULATION_MARGIN).max(0),
    );
    let mut y = area.y;
    let mut left = area.h;
    let envelope_h = MOD_ENVELOPE_PREFERRED_HEIGHT.min(left);
    let envelopes = Rect::new(area.x, y, area.w, envelope_h);
    y += envelope_h;
    left -= envelope_h;
    let gap = MODULATION_GAP.min(left);
    y += gap;
    left -= gap;
    let lfo_h = LFO_PREFERRED_HEIGHT.min(left);
    (envelopes, Rect::new(area.x, y, area.w, lfo_h))
}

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
    selected_id.saturating_sub(1).clamp(0, 2)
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

    #[test]
    fn envelope_knobs_are_the_forms() {
        assert_eq!(ENVELOPE_TITLES, ["Cutoff env.", "Pitch env."]);
        assert_eq!(envelope_amount(0), KnobRange { min: -10.0, max: 10.0, step: 0.01, suffix: " oct" });
        assert_eq!(envelope_amount(1), KnobRange { min: -48.0, max: 48.0, step: 0.01, suffix: " st" });
        assert_eq!(ENVELOPE_TIME, KnobRange { min: 0.0, max: 10.0, step: 0.001, suffix: " s" });
        assert_eq!(ENVELOPE_SUSTAIN, KnobRange { min: 0.0, max: 1.0, step: 0.01, suffix: "" });
        for row in 0..2 {
            let k = envelope_knobs(row);
            assert_eq!(k.len(), ENVELOPE_HEADERS.len());
            assert_eq!(k[0], envelope_amount(row));
            assert_eq!([k[1], k[2], k[3], k[5]], [ENVELOPE_TIME; 4]);
            assert_eq!(k[4], ENVELOPE_SUSTAIN);
        }
    }

    #[test]
    fn lfo_knobs_are_the_forms() {
        assert_eq!(LFO_TITLES.len(), LFO_TARGETS);
        assert_eq!(LFO_AMOUNT_RANGES, [1.0, 1.0, 8.0, 24.0]);
        assert_eq!(LFO_AMOUNT_SUFFIX, ["", "", " oct", " st"]);
        assert_eq!(LFO_PERIOD, KnobRange { min: 0.01, max: 16.0, step: 0.001, suffix: "" });
        assert_eq!(LFO_DELAY, KnobRange { min: 0.0, max: 8.0, step: 0.001, suffix: "" });
        assert_eq!(LFO_ATTACK, LFO_DELAY);
        for target in 0..LFO_TARGETS {
            let k = lfo_amount(target);
            assert_eq!(k.min, -k.max); // symmetric around 0 = off
            assert_eq!(k.max, LFO_AMOUNT_RANGES[target]);
            assert_eq!(k.suffix, LFO_AMOUNT_SUFFIX[target]);
        }
        assert_eq!(lfo_amount(LFO_CUTOFF), KnobRange { min: -8.0, max: 8.0, step: 0.01, suffix: " oct" });
    }

    #[test]
    fn panel_places_both_pages() {
        assert_eq!((MODULATION_PANEL_WIDTH, MODULATION_PANEL_HEIGHT), (660, 434));
        let (envelopes, lfos) = panel_layout(Rect::new(0, 0, MODULATION_PANEL_WIDTH, MODULATION_PANEL_HEIGHT));
        assert_eq!(envelopes, Rect::new(10, 10, 640, MOD_ENVELOPE_PREFERRED_HEIGHT));
        assert_eq!(lfos, Rect::new(10, 166, 640, LFO_PREFERRED_HEIGHT));
        // less room than a page wants: the page gets what is left, never more
        let (envelopes, lfos) = panel_layout(Rect::new(0, 0, 100, 216));
        assert_eq!(envelopes, Rect::new(10, 10, 80, MOD_ENVELOPE_PREFERRED_HEIGHT));
        assert_eq!(lfos, Rect::new(10, 166, 80, 40));
        // no room at all: empty places at the margin (JUCE's removeFromTop clamps)
        assert_eq!(panel_layout(Rect::new(5, 5, 20, 20)), (Rect::new(15, 15, 0, 0), Rect::new(15, 15, 0, 0)));
        assert_eq!(panel_layout(Rect::new(0, 0, 0, 0)), (Rect::new(10, 10, 0, 0), Rect::new(10, 10, 0, 0)));
    }

    #[test]
    fn shape_ids_clamp_at_both_ends() {
        assert_eq!(clamp_shape(i32::MIN), 0);
        assert_eq!(clamp_shape(-5), 0);
        assert_eq!(clamp_shape(4), 2);
        assert_eq!(clamp_shape(i32::MAX), 2);
        let l = ChannelLfo { shape: -3, ..Default::default() };
        assert_eq!(LfoRow::read(&l).shape, 0);
        let row = LfoRow { shape: -2, ..LfoRow::read(&l) };
        let mut back = l.clone();
        row.write_into(&mut back);
        assert_eq!(back.shape, 0);
    }
}
