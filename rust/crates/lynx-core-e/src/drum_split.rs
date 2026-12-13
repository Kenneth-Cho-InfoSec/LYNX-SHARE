//! Splitting a drum kit channel into one sampler channel per pad. Port of `drumPadChannel` /
//! `splitDrumChannel` from `core/FlpImport.cpp`.

use lynx_core::cowvector::CowVector;
use lynx_core::song::pattern::ChannelLoop;
use lynx_core::song::{
    AutomationTargetKind, ChannelDef, InstrumentKind, Note, Song, MAX_MIXER_TRACKS,
};
use lynx_core_d::flsamplers::DrumPad;

// The sampler channel that plays `pad` of the drum channel `original`.
pub fn drum_pad_channel(original: &ChannelDef, pad: &DrumPad, channel: i32) -> ChannelDef {
    let mut def = original.clone();
    def.name = format!("{} - {}", original.name, pad.name);
    def.instrument = InstrumentKind::Sampler;
    def.plugin = Default::default();
    let single = pad.layers.len() == 1;
    def.sample_path = if single { pad.layers[0].path.clone() } else { String::new() };
    // the pad and layer gains ride on the zones, the channel keeps its own volume
    def.zones = pad.layers.clone();
    for z in &mut def.zones {
        z.root_key = 60;
        z.low_key = 0;
        z.high_key = 127; // the pad plays at the sample's pitch
        z.gain *= pad.gain;
    }
    def.pan = (original.pan + pad.pan).clamp(-1.0, 1.0);
    def.sampler = Default::default();
    def.sampler.pitch = (original.sampler.pitch + pad.tune).clamp(-24.0, 24.0);
    def.sampler.fl_velocity_law = true; // FL's host hands FPC the velocity as Init.Vol
    // kit-specific cut groups (don't mix with other channels' groups)
    def.cut_group = if pad.cut_group > 0 { 1000 * (channel + 1) + pad.cut_group } else { 0 };
    def.cut_by = if pad.cut_by > 0 { 1000 * (channel + 1) + pad.cut_by } else { 0 };
    def.mixer_track = (original.mixer_track + pad.mixer_offset).clamp(0, MAX_MIXER_TRACKS - 1);
    def
}

// Replaces channel `channel` with one sampler channel per pad (right after it, on the same mixer
// insert) and moves notes by key: a pad's note goes to its channel, at key 60. Notes on keys
// without a pad are dropped. Channel indices of patterns, automations and clips are adjusted.
pub fn split_drum_channel(song: &mut Song, channel: i32, pads: &[DrumPad]) {
    if channel < 0 || channel >= song.channels.size() as i32 || pads.is_empty() {
        return;
    }
    let original = song.channels[channel as usize].clone();
    let inserted = pads.len() as i32 - 1; // the first pad takes the original channel's place
    let pad_channels: Vec<ChannelDef> = pads.iter().map(|p| drum_pad_channel(&original, p, channel)).collect();

    song.channels.edit()[channel as usize] = pad_channels[0].clone();
    for (i, c) in pad_channels.iter().skip(1).enumerate() {
        song.channels.edit().insert(channel as usize + 1 + i, c.clone());
    }

    // channels after the original shift by `inserted` positions
    let shift = |c: i32| if c > channel { c + inserted } else { c };

    for p in &mut song.patterns {
        let mut kept: Vec<Note> = Vec::new();
        for note in p.notes.iter() {
            let mut n = note.clone();
            if n.channel != channel {
                n.channel = shift(n.channel);
                kept.push(n);
                continue;
            }
            for (i, pad) in pads.iter().enumerate() {
                if pad.key == n.key {
                    n.channel = channel + i as i32;
                    n.key = 60;
                    kept.push(n);
                    break;
                }
            }
        }
        p.notes = CowVector::from_vec(kept);
        p.sort_notes();

        // the Channel Rack's loop points: the pads loop like the kit did
        let mut loops: Vec<ChannelLoop> = Vec::new();
        for l in &p.channel_loops {
            if l.channel != channel {
                loops.push(ChannelLoop { channel: shift(l.channel), setting: l.setting });
                continue;
            }
            for i in 0..pads.len() as i32 {
                loops.push(ChannelLoop { channel: channel + i, setting: l.setting });
            }
        }
        p.channel_loops = loops;
    }

    song.for_each_clip_list(|clips| {
        for c in clips {
            if c.channel >= 0 {
                c.channel = shift(c.channel);
            }
        }
    });

    // Layer children: shifted; a Layer of the kit plays every pad
    for l in song.channels.edit().iter_mut() {
        let mut kids: Vec<i32> = Vec::new();
        for &k in &l.layer.children {
            kids.push(shift(k));
            if k == channel {
                for i in 1..=inserted {
                    kids.push(channel + i);
                }
            }
        }
        l.layer.children = kids;
    }

    song.for_each_target(|t| {
        if matches!(
            t.kind,
            AutomationTargetKind::ChannelVolume
                | AutomationTargetKind::ChannelPan
                | AutomationTargetKind::ChannelParam
                | AutomationTargetKind::ChannelAdjust
        ) && t.index >= 0
        {
            t.index = shift(t.index);
        }
    });

    // the automation clip rows under the kit stay under its pads
    crate::rackauto::channels_inserted(song, channel + 1, inserted);
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::Automation;

    // tests/RackAutomation190ooTests.inc: rackauto190oo_drum_kit_split_keeps_rows_under_the_kit
    #[test]
    fn rackauto190oo_drum_kit_split_keeps_rows_under_the_kit() {
        let mut s = Song::default();
        s.channels.push(ChannelDef { name: "A".into(), ..Default::default() });
        s.channels.push(ChannelDef { name: "B".into(), ..Default::default() });
        let mut a = Automation::default();
        a.name = "x".into();
        a.rack_slot = 1;
        s.automations.push(a); // A [x] B
        let mut pads = vec![DrumPad::default(); 3];
        for (i, p) in pads.iter_mut().enumerate() {
            p.name = (i + 1).to_string();
            p.key = 60 + i as i32;
        }
        split_drum_channel(&mut s, 0, &pads);
        assert_eq!(s.channels.size(), 4); // A - 1, A - 2, A - 3, B
        assert_eq!(s.automations[0].rack_slot, 3);
        assert_eq!(s.channels[0].name, "A - 1");
        assert_eq!(s.channels[3].name, "B");
    }
}
