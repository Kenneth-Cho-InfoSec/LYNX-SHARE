//! Port of the remaining state logic of `src/ui/HintBar.cpp` / `.h` that `lynx-platform::hint_bar` does not
//! already cover: the bar's `setHint` change test and its cut-hint memory (`lastCut` / `hintToKeep`, issue
//! #296), the cut quick-tip text its paint pass records (issues #296 / #301; the fitting itself is the
//! platform's `make_items` / `lay_out`, fed by the host's fonts), the copy / right-click menu model, the
//! `InfoView` title/body split, the `TweakReadout` content state, and the `QuickTipWindow` scale guard
//! (issues #401 / #403) and tip lookup. Painting, `Graphics` and the JUCE windows stay host glue; translated
//! strings arrive through the `words` / chord-text arguments the host supplies.

use std::cell::Cell;

use lynx_platform::hint_bar::{plain, value_gestures, with_markup};
use lynx_platform::value_control::Hint;

/// The mouse words of `plainHint` in English (the host's `tr` supplies its own language's).
pub const ENGLISH_MOUSE_WORDS: [&str; 5] = ["click", "double-click", "right-click", "middle-click", "wheel"];

/// The pre-markup gesture phrase `withMarkup` swaps for [`value_gestures`] (in English; kept translated in the app).
pub const OLD_VALUE_PHRASE: &str = "drag (Ctrl: fine), wheel, Alt+click resets";

/// `HintBar::hintToKeep`'s default window, in seconds.
pub const HINT_TO_KEEP_SECS: f64 = 4.0;

/// How long a `TweakReadout` change is drawn fresh (its paint reads `< 900` ms; the timer that ends it is 950 ms).
pub const TWEAK_FRESH_MS: f64 = 900.0;
pub const TWEAK_TIMER_MS: i32 = 950;

/// `plainHint`: the hint text with the markup turned into words ("[Ctrl][LMB]" -> "Ctrl+click").
pub fn plain_hint(markup: &str, words: &[&str]) -> String {
    plain(markup, words)
}

/// `withMarkup` for the English phrase (the host passes its translated phrase and gestures instead).
pub fn with_markup_en(text: &str) -> String {
    with_markup(text, OLD_VALUE_PHRASE, value_gestures())
}

// --- the bar itself ------------------------------------------------------------------------------

/// `HintBar`'s state: the hint shown, whether it is live, and the last hint that did not fit (issue #296).
#[derive(Clone, Debug, Default)]
pub struct HintBar {
    current: Hint,
    last_cut: Hint,
    last_cut_ms: f64,
    live: bool,
    larger: bool,
}

impl HintBar {
    pub fn current(&self) -> &Hint {
        &self.current
    }
    pub fn live(&self) -> bool {
        self.live
    }
    pub fn larger(&self) -> bool {
        self.larger
    }
    pub fn last_cut(&self) -> &Hint {
        &self.last_cut
    }
    pub fn last_cut_ms(&self) -> f64 {
        self.last_cut_ms
    }

    /// `setLarger`: true when the size changed (the host repaints only then).
    pub fn set_larger(&mut self, larger: bool) -> bool {
        if self.larger == larger {
            return false;
        }
        self.larger = larger;
        true
    }

    /// `setHint`: changes (and returns true) only when text, value, automatable, has-menu, mark or the live flag
    /// changed. Replacing a hint that was the cut one stamps when it went away, so `hint_to_keep` counts from then.
    pub fn set_hint(&mut self, hint: Hint, live: bool, now_ms: f64) -> bool {
        if hint.text == self.current.text
            && hint.value == self.current.value
            && hint.automatable == self.current.automatable
            && hint.has_menu == self.current.has_menu
            && hint.mark == self.current.mark
            && live == self.live
        {
            return false;
        }
        if self.current.text == self.last_cut.text
            && self.current.value == self.last_cut.value
            && (hint.text != self.current.text || hint.value != self.current.value)
        {
            self.last_cut_ms = now_ms;
        }
        self.current = hint;
        self.live = live;
        true
    }

    /// `hintToKeep`: the hint shown, or the cut one for `seconds` after it went away (the pointer crosses other
    /// controls on its way back to the bar). A cut hint with no text is never kept.
    pub fn hint_to_keep(&self, seconds: f64, now_ms: f64) -> &Hint {
        if !self.last_cut.text.is_empty()
            && (self.last_cut.text != self.current.text || self.last_cut.value != self.current.value)
            && now_ms - self.last_cut_ms < seconds * 1000.0
        {
            &self.last_cut
        } else {
            &self.current
        }
    }

    /// The paint pass's cut recording: `cut` is `!text_fits || value_cut` (the host laid the text out with the
    /// platform's `lay_out` at its three font sizes). Returns the quick tip to put on the bar ("" when nothing was
    /// cut): the whole hint with tabs/newlines flattened, plus the whole value when only the value was cut.
    /// A cut hint becomes the last cut one (stamped `now_ms`) unless it already is.
    pub fn record_paint_cut(&mut self, text_fits: bool, value_cut: bool, now_ms: f64, words: &[&str]) -> String {
        let cut = !text_fits || value_cut;
        if cut && (self.last_cut.text != self.current.text || self.last_cut.value != self.current.value) {
            self.last_cut = self.current.clone();
            self.last_cut_ms = now_ms;
        }
        if !cut {
            return String::new();
        }
        let mut tip: String = plain_hint(&with_markup_en(&self.current.text), words).chars().map(|c| if c == '\t' || c == '\n' { ' ' } else { c }).collect();
        if value_cut {
            tip.push_str("  -  ");
            tip.push_str(&self.current.value);
        }
        tip
    }

    /// `copyMenu` as a model: the (trimmed, plain) value and text, each enabled only when there is something to copy.
    pub fn copy_menu(&self, words: &[&str]) -> Vec<MenuItem> {
        let value = plain_hint(&self.current.value, words);
        let value = value.trim();
        let text = plain_hint(&self.current.text, words);
        let text = text.trim();
        vec![
            MenuItem {
                label: if value.is_empty() { "Copy value".to_string() } else { format!("Copy value: {value}") },
                enabled: !value.is_empty(),
            },
            MenuItem { label: "Copy text".to_string(), enabled: !text.is_empty() },
        ]
    }

    /// `rightClickMenu`: the owner's menu (its `onMenu`), a separator when it has items, then the copy items.
    pub fn right_click_menu(&self, owner_items: Vec<MenuItem>, words: &[&str]) -> Vec<MenuEntry> {
        let mut out: Vec<MenuEntry> = owner_items.into_iter().map(MenuEntry::Item).collect();
        if !out.is_empty() {
            out.push(MenuEntry::Separator);
        }
        out.extend(self.copy_menu(words).into_iter().map(MenuEntry::Item));
        out
    }
}

/// One menu row of the copy / right-click menus (the host builds the `PopupMenu` from these).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub label: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Item(MenuItem),
    Separator,
}

/// `HintBar::mouseDown`: the right-click menu opens only for a popup-menu (right) click.
pub fn opens_right_click_menu(is_popup_menu_click: bool) -> bool {
    is_popup_menu_click
}

// --- InfoView --------------------------------------------------------------------------------------

/// `InfoView::setHint`'s split: the title is the text before its first ':' when that colon is at 1..=48
/// (characters, as JUCE counts) and the part before it has no newline; the value joins the body on its own line.
pub fn split_title_body(plain_text: &str, value: &str) -> (String, String) {
    let chars: Vec<char> = plain_text.chars().collect();
    let mut title = String::new();
    let mut body = plain_text.to_string();
    if let Some(colon) = chars.iter().position(|&c| c == ':') {
        if colon > 0 && colon <= 48 && !chars[..colon].contains(&'\n') {
            title = chars[..colon].iter().collect::<String>().trim().to_string();
            body = chars[colon + 1..].iter().collect::<String>().trim().to_string();
        }
    }
    if !value.is_empty() {
        if !body.is_empty() {
            body.push('\n');
        }
        body.push_str(value);
    }
    (title, body)
}

/// `InfoView`'s state: the same hint again changes nothing, and neither does a new hint splitting to the same title/body.
#[derive(Clone, Debug, Default)]
pub struct InfoView {
    title: String,
    body: String,
    last_text: String,
    last_value: String,
}

impl InfoView {
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn body(&self) -> &str {
        &self.body
    }
    /// Before anything has been pointed at, the paint shows its own idle lines instead of an empty box.
    pub fn is_idle(&self) -> bool {
        self.title.is_empty() && self.body.is_empty()
    }

    /// `setHint` with the plain text already made (`plainHint(withMarkup(text)).trim()` in the C++).
    pub fn set_hint_plain(&mut self, hint: &Hint, plain_text: &str) -> bool {
        if hint.text == self.last_text && hint.value == self.last_value {
            return false;
        }
        self.last_text = hint.text.clone();
        self.last_value = hint.value.clone();
        let (title, body) = split_title_body(plain_text.trim(), &hint.value);
        if title == self.title && body == self.body {
            return false;
        }
        self.title = title;
        self.body = body;
        true
    }

    /// `setHint` end to end, with the host's mouse words for `plainHint`.
    pub fn set_hint(&mut self, hint: &Hint, words: &[&str]) -> bool {
        let text = plain_hint(&with_markup_en(&hint.text), words);
        self.set_hint_plain(hint, text.trim())
    }
}

// --- TweakReadout ----------------------------------------------------------------------------------

/// What `TweakReadout::setContent` did: repaint, and whether the fresh-value timer restarted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TweakUpdate {
    pub changed: bool,
    pub restart_timer: bool,
}

/// `TweakReadout`'s state: the last tweaked control's name and value, and when its value last changed.
#[derive(Clone, Debug, Default)]
pub struct TweakReadout {
    name: String,
    value: String,
    changed_ms: f64,
}

impl TweakReadout {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn value(&self) -> &str {
        &self.value
    }
    pub fn has_content(&self) -> bool {
        !self.name.is_empty()
    }

    /// `setContent`: the same name and value does nothing; the same name with a new value stamps the change
    /// time and restarts the 950 ms timer (a new name does not — the highlight carries over).
    pub fn set_content(&mut self, name: &str, value: &str, now_ms: f64) -> TweakUpdate {
        if name == self.name && value == self.value {
            return TweakUpdate::default();
        }
        let restart_timer = name == self.name;
        if restart_timer {
            self.changed_ms = now_ms;
        }
        self.name = name.to_string();
        self.value = value.to_string();
        TweakUpdate { changed: true, restart_timer }
    }

    /// The paint's fresh-value highlight: under 900 ms since the stamp.
    pub fn is_fresh(&self, now_ms: f64) -> bool {
        now_ms - self.changed_ms < TWEAK_FRESH_MS
    }

    /// The name line as painted (two lines under the caption, one line otherwise); "" value never reaches here.
    pub fn displayed_name(&self, two_lines: bool) -> String {
        if self.name.is_empty() {
            return if two_lines { "none yet: move any knob".to_string() } else { "Last tweaked: none".to_string() };
        }
        if two_lines {
            self.name.clone()
        } else {
            format!("Last tweaked: {}", self.name)
        }
    }
}

// --- quick tips of the window ----------------------------------------------------------------------

/// `setQuickTip`'s stored form: "name", or "name\tchord" with the shortcut trimmed and platform-written by `chord`.
pub fn format_quick_tip(name: &str, shortcut: &str, chord: impl Fn(&str) -> String) -> String {
    let shortcut = shortcut.trim();
    if shortcut.is_empty() {
        name.to_string()
    } else {
        format!("{name}\t{}", chord(shortcut))
    }
}

/// One component in `QuickTipWindow::getTipFor`'s walk: its quick tip ("" when none) and whether it is enabled.
#[derive(Clone, Copy, Debug)]
pub struct TipNode<'a> {
    pub tip: &'a str,
    pub enabled: bool,
}

/// `getTipFor`: no tip while a mouse button is down or another modal component blocks; else the tip of the
/// component or the one it is drawn in — walking up at most three parents while the tip is empty — unless that
/// owner is missing, tipless or disabled. `chain` is the component first, then its parents.
pub fn quick_tip_for<'a>(chain: &[TipNode<'a>], mouse_button_down: bool, blocked_by_modal: bool) -> Option<&'a str> {
    if mouse_button_down || blocked_by_modal || chain.is_empty() {
        return None;
    }
    let mut owner = 0;
    for _ in 0..3 {
        if owner >= chain.len() || !chain[owner].tip.is_empty() {
            break;
        }
        owner += 1;
    }
    if owner >= chain.len() {
        return None;
    }
    let node = &chain[owner];
    if node.tip.is_empty() || !node.enabled {
        return None;
    }
    Some(node.tip)
}

/// `QuickTipWindow::scaleFor`: the component-under-mouse scale (without the global zoom) times the global zoom,
/// or the global zoom alone when there is no component.
pub fn scale_for(under_mouse_scale: Option<f32>, global: f32) -> f32 {
    match under_mouse_scale {
        Some(s) => s * global,
        None => global,
    }
}

/// `QuickTipWindow`'s scale memory (issues #401 / #403): the last good scale, and the re-entrancy guard that
/// stops the window asking its own scale again — on the bubble (or a child of it), or while a question is
/// already out, the last good scale (else the global zoom) is answered without asking.
#[derive(Debug, Default)]
pub struct QuickTipScale {
    last_scale: Cell<f32>,
    asking_scale: Cell<bool>,
}

impl QuickTipScale {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn last_scale(&self) -> f32 {
        self.last_scale.get()
    }

    /// `scaleForPointerOn`: `on_self_or_child` is "underMouse is this window or a child of it"; `ask` is
    /// `scaleFor(underMouse)`, called only when the guard passes. A non-positive or non-finite answer changes nothing.
    pub fn scale_for_pointer_on(&self, on_self_or_child: bool, global: f32, ask: impl FnOnce(&Self) -> f32) -> f32 {
        let fallback = if self.last_scale.get() > 0.0 { self.last_scale.get() } else { global };
        if self.asking_scale.get() || on_self_or_child {
            return fallback;
        }
        self.asking_scale.set(true);
        let scale = ask(self);
        self.asking_scale.set(false);
        if scale > 0.0 && scale.is_finite() {
            self.last_scale.set(scale);
        }
        if self.last_scale.get() > 0.0 { self.last_scale.get() } else { fallback }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_platform::value_control::HintMark;

    fn hint(text: &str, value: &str) -> Hint {
        Hint { text: text.into(), value: value.into(), ..Hint::default() }
    }

    const WORDS: [&str; 5] = ENGLISH_MOUSE_WORDS;

    #[test]
    fn a_cut_hint_comes_back_for_a_while_after_it_goes_away() {
        // Community190riCheck case 15 (#296): a long hint is cut at 220 px, then Tempo replaces it.
        let text = "Channel button: [LMB] select  [RMB] menu  [Wheel] scroll the rack, the patterns get a colour in the colour of the channel that plays them";
        let mut bar = HintBar::default();
        assert!(bar.set_hint(hint(text, ""), false, 0.0));
        let tip = bar.record_paint_cut(false, false, 100.0, &WORDS);
        assert!(tip.contains("in the colour of the channel that plays them"), "{tip}");
        assert!(!tip.contains('['), "{tip}");
        assert!(bar.set_hint(hint("Tempo", "140"), false, 200.0));
        assert_eq!(bar.hint_to_keep(HINT_TO_KEEP_SECS, 300.0).text, text);
        assert_eq!(bar.hint_to_keep(0.0, 300.0).text, "Tempo");
        // the window counts from when the cut hint went away (200), not from when it was cut (100)
        assert_eq!(bar.hint_to_keep(HINT_TO_KEEP_SECS, 200.0 + 4000.0).text, "Tempo");
        assert_eq!(bar.hint_to_keep(HINT_TO_KEEP_SECS, 200.0 + 3999.0).text, text);
    }

    #[test]
    fn a_cut_value_shows_whole_in_the_bubble() {
        // #301: the text fits, the long track name in the value pill does not.
        let mut bar = HintBar::default();
        bar.set_hint(Hint { text: "Track".into(), value: "BWB WAVE SOMETHING VERY LONG AND SHORTENED (22)".into(), has_menu: true, ..Hint::default() }, false, 0.0);
        let tip = bar.record_paint_cut(true, true, 10.0, &WORDS);
        assert_eq!(tip, "Track  -  BWB WAVE SOMETHING VERY LONG AND SHORTENED (22)");
        bar.set_hint(hint("Tempo", "140"), false, 20.0);
        assert_eq!(bar.hint_to_keep(HINT_TO_KEEP_SECS, 30.0).text, "Track");
    }

    #[test]
    fn a_fitting_hint_has_no_bubble_but_keeps_the_last_cut() {
        let mut bar = HintBar::default();
        bar.set_hint(hint("Volume: drag", "50%"), false, 0.0);
        assert_eq!(bar.record_paint_cut(true, false, 10.0, &WORDS), "");
        assert_eq!(bar.last_cut_ms(), 0.0);
        // once cut, a fitting paint does not clear the memory the C++ keeps
        assert_eq!(bar.record_paint_cut(false, false, 20.0, &WORDS), "Volume: drag");
        bar.set_hint(hint("Pan", "L"), false, 30.0);
        assert_eq!(bar.record_paint_cut(true, false, 40.0, &WORDS), "");
        assert_eq!(bar.hint_to_keep(HINT_TO_KEEP_SECS, 50.0).text, "Volume: drag");
    }

    #[test]
    fn the_cut_tip_flattens_tabs_and_newlines() {
        let mut bar = HintBar::default();
        bar.set_hint(hint("a\tb\nc", ""), false, 0.0);
        assert_eq!(bar.record_paint_cut(false, false, 1.0, &WORDS), "a b c");
    }

    #[test]
    fn set_hint_changes_only_on_a_real_change() {
        let mut bar = HintBar::default();
        let h = hint("Volume", "50%");
        assert!(bar.set_hint(h.clone(), false, 0.0));
        assert!(!bar.set_hint(h.clone(), false, 100.0));
        assert!(bar.set_hint(h.clone(), true, 100.0)); // live alone is a change
        assert!(bar.set_hint(Hint { automatable: true, ..h.clone() }, true, 100.0));
        assert!(bar.set_hint(Hint { mark: HintMark::Warning, ..h.clone() }, true, 100.0));
        assert!(bar.set_hint(Hint { value: "51%".into(), ..h }, true, 100.0));
    }

    #[test]
    fn only_a_text_or_value_change_stamps_the_cut_hint_leaving() {
        let mut bar = HintBar::default();
        bar.set_hint(hint("Long hint", ""), false, 0.0);
        bar.record_paint_cut(false, false, 100.0, &WORDS);
        // a live-only flip keeps the stamp at the cut time (100)…
        assert!(bar.set_hint(hint("Long hint", ""), true, 500.0));
        assert_eq!(bar.last_cut_ms(), 100.0);
        // …and so does an unchanged re-set (no change at all)
        assert!(!bar.set_hint(hint("Long hint", ""), true, 800.0));
        assert_eq!(bar.last_cut_ms(), 100.0);
        // replacing the text stamps now
        assert!(bar.set_hint(hint("Tempo", "140"), false, 1000.0));
        assert_eq!(bar.last_cut_ms(), 1000.0);
        // a cut hint with empty text is recorded but never kept (hintToKeep needs its text)
        let mut bar = HintBar::default();
        bar.set_hint(hint("", "long value"), false, 0.0);
        bar.record_paint_cut(true, true, 10.0, &WORDS);
        bar.set_hint(hint("Tempo", ""), false, 20.0);
        assert_eq!(bar.hint_to_keep(HINT_TO_KEEP_SECS, 30.0).text, "Tempo");
    }

    #[test]
    fn larger_changes_only_on_a_change() {
        let mut bar = HintBar::default();
        assert!(!bar.set_larger(false));
        assert!(bar.set_larger(true));
        assert!(!bar.set_larger(true));
        assert!(bar.larger());
    }

    #[test]
    fn copy_and_right_click_menus_carry_the_plain_value_and_text() {
        let mut bar = HintBar::default();
        bar.set_hint(hint("Volume: [LMB] drag", "[Ctrl] 50%"), false, 0.0);
        assert_eq!(
            bar.copy_menu(&WORDS),
            vec![
                MenuItem { label: "Copy value: Ctrl 50%".into(), enabled: true },
                MenuItem { label: "Copy text".into(), enabled: true },
            ]
        );
        // nothing to copy: both rows greyed, the value row loses its ": ..." suffix
        let empty = HintBar::default();
        assert_eq!(
            empty.copy_menu(&WORDS),
            vec![MenuItem { label: "Copy value".into(), enabled: false }, MenuItem { label: "Copy text".into(), enabled: false }]
        );
        // the owner's menu first, a separator only when it has items, then the copy rows (#269's named menu)
        let owner = vec![MenuItem { label: "Toolbars".to_string(), enabled: true }];
        let menu = bar.right_click_menu(owner, &WORDS);
        assert_eq!(menu.len(), 4);
        assert_eq!(menu[0], MenuEntry::Item(MenuItem { label: "Toolbars".into(), enabled: true }));
        assert_eq!(menu[1], MenuEntry::Separator);
        let menu = bar.right_click_menu(vec![], &WORDS);
        assert_eq!(menu.len(), 2);
        assert!(matches!(menu[0], MenuEntry::Item(_)));
        assert!(opens_right_click_menu(true) && !opens_right_click_menu(false));
    }

    #[test]
    fn info_view_splits_the_title_at_an_early_colon() {
        assert_eq!(split_title_body("Volume: drag [LMB]", "50%"), ("Volume".into(), "drag [LMB]\n50%".into()));
        assert_eq!(split_title_body("  Volume  :  drag ", ""), ("Volume".into(), "drag".into()));
        assert_eq!(split_title_body("no colon here", ""), ("".into(), "no colon here".into()));
        assert_eq!(split_title_body(": starts with one", ""), ("".into(), ": starts with one".into()));
        // colon at 49 is too late for a title; at 48 it still is one
        let late = format!("{}: drag", "x".repeat(49));
        assert_eq!(split_title_body(&late, "").0, "");
        let edge = format!("{}: drag", "x".repeat(48));
        assert_eq!(split_title_body(&edge, "").1, "drag");
        // a newline before the colon disqualifies it
        assert_eq!(split_title_body("a\nb: drag", "").0, "");
        // the value joins an empty body with no leading newline
        assert_eq!(split_title_body("", "140"), ("".into(), "140".into()));
    }

    #[test]
    fn info_view_repaints_only_when_the_split_changes() {
        let mut view = InfoView::default();
        assert!(view.is_idle());
        let h = hint("Volume: drag", "50%");
        assert!(view.set_hint(&h, &WORDS));
        assert_eq!((view.title(), view.body()), ("Volume", "drag\n50%"));
        assert!(!view.set_hint(&h, &WORDS)); // the same hint again: nothing
        // a different hint text splitting to the same title/body: still nothing
        let same = hint("Volume:  drag ", "50%");
        assert!(!view.set_hint_plain(&same, "Volume: drag"));
        assert!(!view.is_idle());
        assert!(view.set_hint(&hint("Pan: drag", "50%"), &WORDS));
        assert_eq!(view.title(), "Pan");
    }

    #[test]
    fn tweak_readout_stamps_only_a_value_change_under_the_same_name() {
        let mut tweak = TweakReadout::default();
        assert!(!tweak.has_content());
        assert_eq!(tweak.displayed_name(true), "none yet: move any knob");
        assert_eq!(tweak.displayed_name(false), "Last tweaked: none");
        assert_eq!(tweak.set_content("Volume", "50%", 1000.0), TweakUpdate { changed: true, restart_timer: false });
        assert!(tweak.has_content());
        assert_eq!(tweak.displayed_name(true), "Volume");
        assert_eq!(tweak.displayed_name(false), "Last tweaked: Volume");
        // a new name does not stamp: the highlight still counts from the initial 0
        assert!(!tweak.is_fresh(1000.0));
        assert_eq!(tweak.set_content("Volume", "50%", 2000.0), TweakUpdate::default());
        assert_eq!(tweak.set_content("Volume", "51%", 2000.0), TweakUpdate { changed: true, restart_timer: true });
        assert!(tweak.is_fresh(2000.0 + 899.0));
        assert!(!tweak.is_fresh(2000.0 + 900.0));
        // clearing the name is a change without a stamp
        assert_eq!(tweak.set_content("", "", 3000.0), TweakUpdate { changed: true, restart_timer: false });
        assert!(!tweak.has_content());
    }

    #[test]
    fn quick_tip_text_trims_the_shortcut_and_uses_the_platform_chord() {
        let chord = |s: &str| s.replace("Alt", "OPT");
        assert_eq!(format_quick_tip("Volume", "", chord), "Volume");
        assert_eq!(format_quick_tip("Volume", "  ", chord), "Volume");
        assert_eq!(format_quick_tip("Volume", " Alt+V ", chord), "Volume\tOPT+V");
    }

    #[test]
    fn the_tip_lookup_walks_up_three_parents_and_never_past_a_disabled_owner() {
        let n = |tip: &'static str, enabled: bool| TipNode { tip, enabled };
        assert_eq!(quick_tip_for(&[n("Volume", true)], false, false), Some("Volume"));
        assert_eq!(quick_tip_for(&[n("", true), n("Volume\tCtrl+V", true)], false, false), Some("Volume\tCtrl+V"));
        // three steps up is the furthest the C++ loop reaches
        assert_eq!(quick_tip_for(&[n("", true), n("", true), n("", true), n("deep", true)], false, false), Some("deep"));
        assert_eq!(quick_tip_for(&[n("", true), n("", true), n("", true), n("", true), n("too deep", true)], false, false), None);
        // a button down, or a modal block, hides every tip
        assert_eq!(quick_tip_for(&[n("Volume", true)], true, false), None);
        assert_eq!(quick_tip_for(&[n("Volume", true)], false, true), None);
        // the owner found (even by walking) must be enabled; a disabled owner does not pass the tip upward
        assert_eq!(quick_tip_for(&[n("Volume", false)], false, false), None);
        assert_eq!(quick_tip_for(&[n("", true), n("Parent", false), n("Grandparent", true)], false, false), None);
        assert_eq!(quick_tip_for(&[], false, false), None);
    }

    #[test]
    fn the_quick_tip_scale_never_asks_its_own_scale() {
        // Crashes190vl #401/#403: pointer on the bubble itself, or a question coming back round, gets the last
        // good scale (else the global zoom) without asking again.
        assert_eq!(scale_for(None, 1.5), 1.5);
        assert_eq!(scale_for(Some(2.0), 1.5), 3.0);
        let scale = QuickTipScale::new();
        // on the bubble before anything was learned: the global zoom, and `ask` is never called
        assert_eq!(scale.scale_for_pointer_on(true, 1.5, |_| panic!("must not ask")), 1.5);
        // a good answer is learned and kept
        assert_eq!(scale.scale_for_pointer_on(false, 1.5, |_| 3.0), 3.0);
        assert_eq!(scale.last_scale(), 3.0);
        assert_eq!(scale.scale_for_pointer_on(true, 1.5, |_| panic!("must not ask")), 3.0);
        // a question that comes back round through `ask` gets the last good scale, not a recursion
        let round = scale.scale_for_pointer_on(false, 1.5, |s| {
            assert_eq!(s.scale_for_pointer_on(false, 1.5, |_| panic!("must not re-ask")), 3.0);
            2.25
        });
        assert_eq!(round, 2.25);
        // useless answers (0, negative, NaN, infinite) never replace the last good scale
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(scale.scale_for_pointer_on(false, 1.5, |_| bad), 2.25, "{bad}");
        }
        // and with nothing learned, a useless answer falls back to the global zoom
        let fresh = QuickTipScale::new();
        assert_eq!(fresh.scale_for_pointer_on(false, 1.25, |_| 0.0), 1.25);
        assert_eq!(fresh.last_scale(), 0.0);
    }
}
