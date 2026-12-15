//! Port of the menu model of `src/ui/CleanVoiceMenu.h`: the three "Clean voice" lines shared by the Simple
//! layout's track menu and the Mixer's track menu. The chain itself is `lynx-dsp-e::clean_voice`
//! (`core/CleanVoice.h`); the JUCE `PopupMenu` and the warning box are the host's.
//!
//! The menu is data: an item carries its text, what it does, whether it is enabled and whether it is ticked.

/// What a menu item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Puts (or replaces) the chain on the insert, with or without the noise-reduction slot.
    Apply { noise_reduction: bool },
    /// Takes the chain's slots off the insert.
    Remove,
}

/// One menu item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub text: &'static str,
    pub action: Action,
    pub enabled: bool,
    pub ticked: bool,
}

/// One menu entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Item(Item),
    Separator,
}

/// How many effect slots the chain needs: 4, or 5 with the noise-reduction slot in front. The C++ warning
/// names this count when the insert has no room (`cleanvoice::chain (options).size()`).
pub fn chain_slots(noise_reduction: bool) -> usize {
    4 + usize::from(noise_reduction)
}

/// The submenu: Clean voice / with noise reduction (the one in use is ticked) and Remove.
///
/// `insert` is the mixer insert (`> 0` to apply: the Master and a missing insert take none), `present` is
/// whether the insert holds the chain and `noise_reduction` whether that chain includes the denoiser.
pub fn menu(insert: i32, present: bool, noise_reduction: bool) -> Vec<Entry> {
    // the C++ `noise = has && cleanvoice::hasNoiseReduction (song, insert)`
    let noise = present && noise_reduction;
    let item = |text, action, enabled, ticked| {
        Entry::Item(Item { text, action, enabled, ticked })
    };
    vec![
        item("Clean voice", Action::Apply { noise_reduction: false }, insert > 0, present && !noise),
        item("Clean voice with noise reduction", Action::Apply { noise_reduction: true }, insert > 0, noise),
        Entry::Separator,
        item("Remove Clean voice", Action::Remove, present, false),
    ]
}

/// What the host does after trying to apply the chain: nothing, or the warning that there was no room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyResult {
    Applied,
    NoRoom { needed: usize },
}

/// The warning decision of `applyCleanVoice`: on failure the box names the chain's slot count.
pub fn apply_result(applied: bool, noise_reduction: bool) -> ApplyResult {
    if applied {
        ApplyResult::Applied
    } else {
        ApplyResult::NoRoom { needed: chain_slots(noise_reduction) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(entries: &[Entry]) -> Vec<&'static str> {
        entries
            .iter()
            .filter_map(|e| match e {
                Entry::Item(i) => Some(i.text),
                Entry::Separator => None,
            })
            .collect()
    }

    /// The chain sizes are `tests/BandlabExtras190chTests.inc`'s `bl190ch_clean_voice_chain_settings`
    /// (`plain.size() == 4`, `noisy.size() == 5`); the menu rules are `cleanVoiceMenu` in
    /// `src/ui/CleanVoiceMenu.h`.
    #[test]
    fn bl190ch_clean_voice_chain_slot_counts() {
        assert_eq!(chain_slots(false), 4);
        assert_eq!(chain_slots(true), 5);
    }

    #[test]
    fn menu_lines_and_order() {
        let m = menu(2, false, false);
        assert_eq!(texts(&m), ["Clean voice", "Clean voice with noise reduction", "Remove Clean voice"]);
        assert!(matches!(m[2], Entry::Separator));
        assert_eq!(m.len(), 4);
    }

    #[test]
    fn apply_items_need_a_real_insert_and_remove_needs_the_chain() {
        // insert > 0 enables both apply lines, whether or not the chain is there
        let none = menu(1, false, false);
        assert!(matches!(none[0], Entry::Item(Item { enabled: true, .. })));
        assert!(matches!(none[1], Entry::Item(Item { enabled: true, .. })));
        assert!(matches!(none[3], Entry::Item(Item { enabled: false, .. })));
        // the Master (0) and a missing insert (-1) cannot apply, but an existing chain can still be removed
        for insert in [0, -1] {
            let m = menu(insert, true, false);
            assert!(matches!(m[0], Entry::Item(Item { enabled: false, .. })));
            assert!(matches!(m[1], Entry::Item(Item { enabled: false, .. })));
            assert!(matches!(m[3], Entry::Item(Item { enabled: true, .. })));
        }
    }

    #[test]
    fn the_chain_in_use_is_ticked() {
        let plain = menu(2, true, false);
        assert!(matches!(plain[0], Entry::Item(Item { ticked: true, .. })));
        assert!(matches!(plain[1], Entry::Item(Item { ticked: false, .. })));
        let noisy = menu(2, true, true);
        assert!(matches!(noisy[0], Entry::Item(Item { ticked: false, .. })));
        assert!(matches!(noisy[1], Entry::Item(Item { ticked: true, .. })));
        // a noise flag without the chain cannot tick anything
        let absent = menu(2, false, true);
        assert!(matches!(absent[0], Entry::Item(Item { ticked: false, .. })));
        assert!(matches!(absent[1], Entry::Item(Item { ticked: false, .. })));
    }

    #[test]
    fn items_carry_their_action() {
        let m = menu(3, true, true);
        assert!(matches!(m[0], Entry::Item(Item { action: Action::Apply { noise_reduction: false }, .. })));
        assert!(matches!(m[1], Entry::Item(Item { action: Action::Apply { noise_reduction: true }, .. })));
        assert!(matches!(m[3], Entry::Item(Item { action: Action::Remove, .. })));
    }

    #[test]
    fn a_failed_apply_warns_with_the_chain_size() {
        assert_eq!(apply_result(true, false), ApplyResult::Applied);
        assert_eq!(apply_result(false, false), ApplyResult::NoRoom { needed: 4 });
        assert_eq!(apply_result(false, true), ApplyResult::NoRoom { needed: 5 });
    }
}
