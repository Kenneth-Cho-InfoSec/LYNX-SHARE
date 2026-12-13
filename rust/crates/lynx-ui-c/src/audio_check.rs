//! Port of `src/core/AudioCheck.{h,cpp}` and `src/ui/AudioCheck.cpp`: the first-start audio check's verdict, the "what to
//! try next" device list, the level bar's dB scale, and the panel's stage machine, advice texts and layout. Opening a
//! device and the widgets are host glue.

use crate::render::{Paint, Rect};

/// Above this peak (−40 dBFS) the tone reached the device.
pub const REACHED_PEAK: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// no output device is open
    NoDevice,
    /// the tone never reached the device
    NotReached,
    /// it reached the device but nobody heard it
    ReachedNotHeard,
    Works,
}

pub fn verdict(device_open: bool, peak: f32, heard: bool) -> Verdict {
    if !device_open {
        return Verdict::NoDevice;
    }
    if heard {
        return Verdict::Works;
    }
    if peak >= REACHED_PEAK {
        Verdict::ReachedNotHeard
    } else {
        Verdict::NotReached
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub type_: String,
    pub name: String,
}

impl Choice {
    pub fn new(type_: &str, name: &str) -> Self {
        Self { type_: type_.into(), name: name.into() }
    }
}

fn rank(os: &str, type_: &str) -> usize {
    const WINDOWS: [&str; 5] = ["Windows Audio", "DirectSound", "ASIO", "Windows Audio (Exclusive Mode)", "Windows Audio (Low Latency Mode)"];
    const LINUX: [&str; 3] = ["PipeWire", "ALSA", "JACK"];
    const MACOS: [&str; 1] = ["CoreAudio"];
    let order: &[&str] = match os {
        "windows" => &WINDOWS,
        "linux" => &LINUX,
        _ => &MACOS,
    };
    order.iter().position(|t| *t == type_).unwrap_or(order.len())
}

/// What to try after "I heard nothing", best first, never the current device.
pub fn alternatives(os: &str, current: &Choice, available: &[(String, Vec<String>)], max_count: usize) -> Vec<Choice> {
    let mut out: Vec<Choice> = Vec::new();
    let add = |out: &mut Vec<Choice>, c: Choice| {
        if out.len() < max_count && &c != current && !c.name.is_empty() && !out.contains(&c) {
            out.push(c);
        }
    };
    // the current type's other devices (at most two, so other drivers still get a place)
    let mut same = 0;
    for (type_, names) in available {
        if type_ == &current.type_ {
            for n in names {
                let c = Choice::new(type_, n);
                if same < 2 && &c != current {
                    add(&mut out, c);
                    same += 1;
                }
            }
        }
    }
    // then each other type's first (default) device, in the system's order
    let mut others: Vec<&(String, Vec<String>)> = available.iter().filter(|t| &t.0 != &current.type_ && !t.1.is_empty()).collect();
    others.sort_by_key(|t| rank(os, &t.0));
    for (type_, names) in others {
        add(&mut out, Choice::new(type_, &names[0]));
    }
    // room left: more of the current type
    for (type_, names) in available {
        if type_ == &current.type_ {
            for n in names {
                add(&mut out, Choice::new(type_, n));
            }
        }
    }
    out
}

/// The level bar's dB scale (−60…0 dBFS) as an x inside a bar of `width`.
pub fn level_to_x(level: f32, width: i32) -> f32 {
    let db = if level <= 0.0 { -60.0 } else { (20.0 * level.log10()).max(-60.0) };
    width as f32 * ((db + 60.0) / 60.0).clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    /// nothing played yet
    #[default]
    Ready,
    /// played: did you hear it?
    Asked,
    Answered,
}

/// The panel's model.
#[derive(Clone, Debug, Default)]
pub struct Panel {
    pub stage: Stage,
    pub peak_seen: f32,
    pub shown_level: f32,
    pub heard: Option<bool>,
    pub verdict: Option<Verdict>,
    pub advice: String,
    pub advice_is_good: bool,
    pub tries: Vec<Choice>,
    pub device: String,
    pub device_open: bool,
    pub sample_device: bool,
}

impl Panel {
    pub fn new(device: &str, device_open: bool) -> Self {
        Self { device: device.into(), device_open, ..Self::default() }
    }

    pub fn question_visible(&self) -> bool {
        self.stage != Stage::Ready
    }

    pub fn play_enabled(&self) -> bool {
        self.device_open || self.sample_device
    }

    /// `playTone`: the peak starts again and the question appears.
    pub fn play_tone(&mut self) {
        self.peak_seen = 0.0;
        self.stage = Stage::Asked;
        self.advice.clear();
        self.tries.clear();
    }

    /// The meter's 30 Hz update: a held peak and the shown level.
    pub fn meter(&mut self, level: f32) {
        if (level - self.shown_level).abs() < 1.0e-4 && self.peak_seen == self.peak_seen.max(level) {
            // still updates the held peak below
        }
        self.peak_seen = self.peak_seen.max(level);
        self.shown_level = level;
    }

    pub fn answer(&mut self, yes: bool) {
        self.heard = Some(yes);
        self.stage = Stage::Answered;
        let v = verdict(self.device_open || self.sample_device, self.peak_seen, yes);
        self.show_advice(v);
    }

    pub fn show_advice(&mut self, v: Verdict) {
        self.verdict = Some(v);
        self.tries.clear();
        self.advice_is_good = v == Verdict::Works;
        self.advice = match v {
            Verdict::Works => "Sound works. You're ready to make music.".into(),
            Verdict::ReachedNotHeard => "The tone reached the device, so the sound goes out somewhere you aren't listening: check that your speakers or headphones are on this device, turned on and not muted, and the system volume. Or try another device:".into(),
            Verdict::NotReached => "The tone never reached the device: the driver isn't playing. Try another device or driver:".into(),
            Verdict::NoDevice => "No audio output device is open. Choose one:".into(),
        };
    }

    /// Offers the alternatives (the buttons' labels).
    pub fn offer_alternatives(&mut self, os: &str, current: &Choice, available: &[(String, Vec<String>)], max_count: usize) {
        if self.verdict == Some(Verdict::Works) {
            return;
        }
        self.tries = alternatives(os, current, available, max_count);
    }

    pub fn try_label(c: &Choice) -> String {
        format!("Try {}: {}", c.type_, c.name)
    }

    /// `preferredHeight`: the device line and play row, the question, the advice and a row per try.
    pub fn preferred_height(&self, width: i32, advice_height: i32) -> i32 {
        let mut h = 22 + 6 + 28 + 8;
        if self.stage != Stage::Ready {
            h += 26 + 4;
        }
        if !self.advice.is_empty() {
            let _ = width;
            h += advice_height + 6;
        }
        h += self.tries.len() as i32 * 30;
        h + 4
    }

    /// `--snapshot`: 0 ready, 1 playing, 2 heard, 3 reached but not heard, 4 never reached.
    pub fn show_state(&mut self, state: i32) {
        self.sample_device = true;
        self.device_open = true;
        if state == 1 {
            self.stage = Stage::Asked;
            self.shown_level = 0.42;
            self.peak_seen = 0.5;
        } else if state >= 2 {
            self.stage = Stage::Asked;
            self.peak_seen = if state == 4 { 0.0 } else { 0.5 };
            self.shown_level = 0.0;
            self.answer(state == 2);
        }
    }

    /// `resized()`: the device line, the play row, the answers, the advice and the try buttons.
    pub fn layout(&self, width: i32, height: i32, advice_height: i32) -> PanelLayout {
        let mut r = Rect::new(0, 0, width, height);
        let mut l = PanelLayout::default();
        l.device = r.remove_from_top(22);
        r.remove_from_top(6);
        let mut row = r.remove_from_top(28);
        l.play = row.remove_from_left(150.max(0) + 16);
        row.remove_from_left(10);
        l.bar = row.reduced(0, 7);
        r.remove_from_top(8);
        if self.stage != Stage::Ready {
            row = r.remove_from_top(26);
            l.nothing = row.remove_from_right(130 + 16);
            row.remove_from_right(6);
            l.heard = row.remove_from_right(110 + 16);
            l.question = row;
            r.remove_from_top(4);
        }
        if !self.advice.is_empty() {
            l.advice = r.remove_from_top(advice_height);
            r.remove_from_top(6);
        }
        for _ in &self.tries {
            l.tries.push(r.remove_from_top(26));
            r.remove_from_top(4);
        }
        l
    }

    /// The bar: the level fill up to its dB position, the held peak tick.
    pub fn paint_bar(&self, p: &mut impl Paint, r: Rect, bg0: u32, meter_low: u32, meter_clip: u32, border_strong: u32, text_primary: u32) {
        p.fill_rounded_rect(r, 3.0, bg0);
        let x = level_to_x(self.shown_level, r.w);
        p.fill_rounded_rect(Rect::new(r.x, r.y, (x as i32).clamp(0, r.w), r.h), 2.0, meter_low);
        let _ = meter_clip;
        if self.peak_seen > 0.0 {
            let px = level_to_x(self.peak_seen, r.w);
            p.fill_rect(Rect::new(r.x + px as i32 - 1, r.y + 1, 2, r.h - 2), text_primary);
        }
        p.stroke_rounded_rect(r, 3.0, border_strong);
    }
}

#[derive(Clone, Debug, Default)]
pub struct PanelLayout {
    pub device: Rect,
    pub play: Rect,
    pub bar: Rect,
    pub question: Rect,
    pub heard: Rect,
    pub nothing: Rect,
    pub advice: Rect,
    pub tries: Vec<Rect>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::NullPaint;

    #[test]
    fn verdict_follows_the_peak_and_the_answer() {
        assert_eq!(verdict(false, 1.0, true), Verdict::NoDevice);
        assert_eq!(verdict(true, 0.5, true), Verdict::Works);
        assert_eq!(verdict(true, REACHED_PEAK, false), Verdict::ReachedNotHeard);
        assert_eq!(verdict(true, REACHED_PEAK - 0.001, false), Verdict::NotReached);
    }

    fn available() -> Vec<(String, Vec<String>)> {
        vec![
            ("ASIO".into(), vec!["FL Studio ASIO".into()]),
            ("Windows Audio".into(), vec!["Speakers".into(), "Headphones".into(), "USB".into()]),
            ("DirectSound".into(), vec!["Primary Sound Driver".into()]),
        ]
    }

    #[test]
    fn alternatives_put_the_current_type_first_then_the_ordered_others() {
        let current = Choice::new("Windows Audio", "Speakers");
        let out = alternatives("windows", &current, &available(), 4);
        assert_eq!(out[0], Choice::new("Windows Audio", "Headphones"));
        assert_eq!(out[1], Choice::new("Windows Audio", "USB"));
        assert_eq!(out[2], Choice::new("DirectSound", "Primary Sound Driver"));
        assert_eq!(out[3], Choice::new("ASIO", "FL Studio ASIO"));
        assert!(!out.contains(&current));
    }

    #[test]
    fn alternatives_respect_the_limit_and_skip_empty_types() {
        let current = Choice::new("ASIO", "FL Studio ASIO");
        let mut avail = available();
        avail.push(("JACK".into(), vec![]));
        let out = alternatives("linux", &current, &avail, 2);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], Choice::new("Windows Audio", "Speakers"), "linux ranks ALSA above PipeWire, unknown types last");
        assert!(out.iter().all(|c| c.type_ != "JACK"));
    }

    #[test]
    fn level_bar_maps_db() {
        assert_eq!(level_to_x(0.0, 100), 0.0);
        assert_eq!(level_to_x(1.0, 100), 100.0);
        assert!((level_to_x(0.1, 100) - 100.0 * (40.0 / 60.0)).abs() < 0.01);
    }

    #[test]
    fn stage_machine_plays_asks_and_answers() {
        let mut panel = Panel::new("Speakers", true);
        assert_eq!(panel.stage, Stage::Ready);
        assert!(!panel.question_visible());
        assert!(panel.play_enabled());
        panel.play_tone();
        assert_eq!(panel.stage, Stage::Asked);
        assert!(panel.question_visible());
        panel.meter(0.2);
        panel.meter(0.1);
        assert_eq!(panel.peak_seen, 0.2, "the peak is held");
        panel.answer(false);
        assert_eq!(panel.stage, Stage::Answered);
        assert_eq!(panel.verdict, Some(Verdict::ReachedNotHeard));
        assert!(!panel.advice.is_empty() && !panel.advice_is_good);
    }

    #[test]
    fn no_device_disables_play() {
        let mut panel = Panel::new("", false);
        assert!(!panel.play_enabled());
        panel.answer(false);
        assert_eq!(panel.verdict, Some(Verdict::NoDevice));
        assert_eq!(panel.advice, "No audio output device is open. Choose one:");
    }

    #[test]
    fn a_heard_tone_is_the_good_verdict() {
        let mut panel = Panel::new("Speakers", true);
        panel.play_tone();
        panel.meter(0.5);
        panel.answer(true);
        assert_eq!(panel.verdict, Some(Verdict::Works));
        assert!(panel.advice_is_good);
        assert!(panel.tries.is_empty());
    }

    #[test]
    fn alternatives_are_offered_after_a_bad_verdict() {
        let mut panel = Panel::new("Speakers", true);
        panel.play_tone();
        panel.answer(false);
        panel.offer_alternatives("windows", &Choice::new("Windows Audio", "Speakers"), &available(), 4);
        assert_eq!(panel.tries.len(), 4);
        assert_eq!(Panel::try_label(&panel.tries[0]), "Try Windows Audio: Headphones");
        panel.answer(true);
        panel.offer_alternatives("windows", &Choice::new("Windows Audio", "Speakers"), &available(), 4);
        assert!(panel.tries.is_empty(), "nothing to try when it works");
    }

    #[test]
    fn snapshot_states() {
        let mut panel = Panel::new("Speakers", true);
        panel.show_state(1);
        assert_eq!(panel.stage, Stage::Asked);
        assert_eq!(panel.peak_seen, 0.5);
        let mut panel = Panel::new("Speakers", true);
        panel.show_state(4);
        assert_eq!(panel.peak_seen, 0.0);
        assert_eq!(panel.verdict, Some(Verdict::NotReached));
    }

    #[test]
    fn height_and_layout_stack() {
        let mut panel = Panel::new("Speakers", true);
        assert_eq!(panel.preferred_height(400, 0), 22 + 6 + 28 + 8 + 4);
        panel.play_tone();
        panel.answer(false);
        panel.advice = "x".into();
        panel.tries = vec![Choice::new("ASIO", "x"), Choice::new("ALSA", "y")];
        assert_eq!(panel.preferred_height(400, 20), 22 + 6 + 28 + 8 + 30 + 26 + 60 + 4);
        let l = panel.layout(400, panel.preferred_height(400, 20), 20);
        assert_eq!(l.device, Rect::new(0, 0, 400, 22));
        assert_eq!(l.play, Rect::new(0, 28, 166, 28));
        assert!(l.nothing.right() > l.heard.right());
        assert!(l.question.y > l.play.y);
        assert!(l.advice.y > l.question.y);
        assert_eq!(l.tries.len(), 2);
        assert!(l.tries[1].y > l.tries[0].y);
    }

    #[test]
    fn bar_paints_headless() {
        let mut panel = Panel::new("Speakers", true);
        panel.meter(0.3);
        panel.paint_bar(&mut NullPaint, Rect::new(0, 0, 100, 14), 0xff000000, 0xff00ff00, 0xffff0000, 0xff444444, 0xffffffff);
    }
}
