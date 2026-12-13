//! Port of the small Channel Rack operations in `src/core/RackOps.cpp` the rack menu needs: "Cut itself" and the cut
//! group text.

use lynx_core::song::ChannelDef;

/// One state for every "Cut itself" control (rack menu, sample panel, Misc page).
pub fn channel_cuts_itself(c: &ChannelDef) -> bool {
    (c.cut_group != 0 && c.cut_group == c.cut_by && !c.cut_others_only) || c.sampler.cut
}

pub fn set_channel_cuts_itself(c: &mut ChannelDef, channel: i32, on: bool) {
    c.cut_group = if on { 1000 + channel } else { 0 };
    c.cut_by = c.cut_group;
    c.cut_others_only = false;
    c.cut_at_note_end = false;
    c.sampler.cut = on;
}

/// The cut-group number as the Misc tab shows it: "--" for none, "self" for the channel's own group, else the number.
pub fn cut_group_text(group: i32, channel: i32) -> String {
    if group <= 0 {
        "--".into()
    } else if group == 1000 + channel {
        "self".into()
    } else {
        group.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_itself_round_trips() {
        let mut c = ChannelDef::default();
        assert!(!channel_cuts_itself(&c));
        set_channel_cuts_itself(&mut c, 3, true);
        assert!(channel_cuts_itself(&c));
        assert_eq!((c.cut_group, c.cut_by), (1003, 1003));
        assert_eq!(cut_group_text(c.cut_group, 3), "self");
        assert_eq!(cut_group_text(c.cut_group, 4), "1003");
        assert_eq!(cut_group_text(0, 4), "--");
        let mut flm = c.clone();
        flm.cut_others_only = true; // an FLM cut group spares the channel that plays
        flm.sampler.cut = false;
        assert!(!channel_cuts_itself(&flm));
        set_channel_cuts_itself(&mut c, 3, false);
        assert!(!channel_cuts_itself(&c));
        assert_eq!((c.cut_group, c.cut_by), (0, 0));
        c.sampler.cut = true; // the old sampler flag counts too
        assert!(channel_cuts_itself(&c));
    }
}
