//! Port of `src/core/FlClipMenu.h`: FL Studio 2026's audio clip menu as a JUCE-free model (round 190dz).
//! The Playlist builds its audio clip menu from this list in this order.

use lynx_core::song::clip::{split_clip, Clip};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Header,
    Item,
    Check,
    Submenu,
    Separator,
    ColumnBreak,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Have {
    /// LYNX performs it.
    Yes,
    /// FL greys it in the menu's usual state and LYNX shows it greyed there.
    GreyedOnly,
    /// LYNX cannot do it yet (left out of LYNX's menu).
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub text: String,
    pub have: Have,
    /// FL's underlined letter ('&' in its captions), 0 = none.
    pub mnemonic: char,
    /// FL shows it only in some states (Crossfade selected).
    pub conditional: bool,
}

impl Entry {
    fn new(kind: Kind, text: &str) -> Self {
        Self { kind, text: text.into(), have: Have::Yes, mnemonic: '\0', conditional: false }
    }
    fn with_have(mut self, have: Have) -> Self { self.have = have; self }
    fn with_mnemonic(mut self, m: char) -> Self { self.mnemonic = m; self }
    fn conditional(mut self) -> Self { self.conditional = true; self }
}

/// FL's menu for one audio clip, in FL's order.
pub fn fl() -> Vec<Entry> {
    use Kind::*;
    use Have::*;
    vec![
        Entry::new(Header, "Audio clip"),
        Entry::new(Item, "Preview").with_mnemonic('P'),
        Entry::new(Separator, ""),
        Entry::new(Check, "Muted"),
        Entry::new(Separator, ""),
        Entry::new(Item, "Rename and color...").with_mnemonic('R'),
        Entry::new(Item, "Change color..."),
        Entry::new(Item, "Random color"),
        Entry::new(Item, "Change icon..."),
        Entry::new(Separator, ""),
        Entry::new(Submenu, "Select source channel").with_mnemonic('S'),
        Entry::new(Item, "Channel settings").with_mnemonic('C'),
        Entry::new(Item, "Make unique").with_mnemonic('M'),
        Entry::new(Item, "Select all similar clips"),
        Entry::new(Item, "Delete"),
        Entry::new(Separator, ""),
        Entry::new(Item, "Properties...").with_mnemonic('o'),
        Entry::new(Header, "Region"),
        Entry::new(Submenu, "Select region"),
        Entry::new(Submenu, "Chop"),
        Entry::new(ColumnBreak, ""),
        Entry::new(Header, "Sample"),
        Entry::new(Item, "Make unique as sample").with_mnemonic('u'),
        Entry::new(Item, "Edit sample").with_mnemonic('E'),
        Entry::new(Item, "Pitch-correct sample").with_mnemonic('P'),
        Entry::new(Item, "Time-warp sample").with_mnemonic('T'),
        Entry::new(Item, "Extract stems from sample"),
        Entry::new(Item, "Deverb"),
        Entry::new(Item, "Detect tempo").with_mnemonic('D'),
        Entry::new(Item, "Fit to tempo").with_mnemonic('F'),
        Entry::new(Header, "Automation"),
        Entry::new(Submenu, "Automate").with_mnemonic('A'),
        Entry::new(Submenu, "Crossfade with").with_mnemonic('f'),
        Entry::new(Header, "Fades"),
        Entry::new(Item, "Reset fades"),
        Entry::new(Item, "Crossfade selected").conditional(),
        Entry::new(Submenu, "Fade in curve"),
        Entry::new(Submenu, "Fade out curve"),
    ]
}

/// The clip menu's "Fade in curve" / "Fade out curve" submenu.
pub fn fade_curve() -> Vec<Entry> {
    use Kind::*;
    use Have::*;
    vec![
        Entry::new(Item, "Reset"),
        Entry::new(Item, "Normalize"),
        Entry::new(Item, "Normalize selection as a group"),
        Entry::new(Item, "Create crossfade"),
        Entry::new(Check, "Manual").with_have(GreyedOnly),
        Entry::new(Header, "Declicker"),
        Entry::new(Check, "Automatic"),
        Entry::new(Check, "Disabled"),
        Entry::new(Check, "Enabled"),
        Entry::new(Header, "Curve shape"),
        Entry::new(Check, "Smooth curve"),
        Entry::new(Check, "Single curve"),
    ]
}

/// LYNX's own audio clip items with no FL counterpart (kept: add, never remove), in a third column.
pub fn lynx_extras() -> Vec<&'static str> {
    vec![
        "Color palette",
        "Split here",
        "Split at silence...",
        "Merge clips",
        "Reverse",
        "Convert to MIDI",
        "Convert to MIDI (polyphonic)...",
        "Edit notes (polyphonic)...",
        "Slice to New MIDI Track...",
        "Pitch... (semitones, cents, keep length)",
        "Normalize",
        "Clip volume",
        "Clip envelope",
        "Auto-warp",
        "Quantize audio",
        "Edit in ARA plugin",
        "Open in a new Sampler channel",
        "Show the file in Explorer",
        "Cut",
        "Copy",
        "Paste here",
    ]
}

/// What LYNX shows of FL's list: FL's entries without the missing ones, Crossfade with only while it is greyed in FL
/// (`crossfade_with_greyed`: no other channel's audio clip overlaps the clicked one), Crossfade selected only when FL
/// shows it.
pub fn shown(crossfade_with_greyed: bool, crossfade_selected_shown: bool) -> Vec<Entry> {
    fl().into_iter()
        .filter(|e| {
            if e.have == Have::Missing { return false; }
            if e.have == Have::GreyedOnly && !crossfade_with_greyed { return false; }
            if e.conditional && !crossfade_selected_shown { return false; }
            true
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Region {
    /// Frames of the file, [first, end).
    pub first: i64,
    pub end: i64,
}

/// Regions from cue markers (SampleData::markerStarts, frames of the file).
pub fn sample_regions(mut markers: Vec<i64>, frames: i64) -> Vec<Region> {
    markers.sort();
    markers.dedup();
    let mut out = Vec::new();
    for i in 0..markers.len() {
        let first = markers[i].clamp(0, frames);
        let end = if i + 1 < markers.len() { markers[i + 1].clamp(0, frames) } else { frames };
        if end > first {
            out.push(Region { first, end });
        }
    }
    out
}

/// A region as the clip's start offset and length in ticks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipWindow {
    pub offset: i64,
    pub length: i64,
}

/// `span_first` / `span_frames` = the part of the file the channel plays, `per_tick` = frames per tick.
pub fn region_window(r: Region, span_first: i64, span_frames: i64, per_tick: f64) -> Option<ClipWindow> {
    if per_tick <= 0.0 {
        return None;
    }
    let first = (r.first - span_first).clamp(0, span_frames);
    let end = (r.end - span_first).clamp(0, span_frames);
    let offset = ((first as f64) / per_tick).round() as i64;
    let length = (((end - first) as f64) / per_tick).round() as i64;
    if length <= 0 { return None; }
    Some(ClipWindow { offset, length })
}

/// The song ticks where `clip` is cut for "Chop into regions": start/end of every region inside the clip.
pub fn region_cuts(windows: &[ClipWindow], clip: &Clip) -> Vec<i64> {
    let mut cuts = Vec::new();
    for w in windows {
        for edge in [w.offset, w.offset + w.length] {
            let t = clip.start + (edge - clip.offset);
            if t > clip.start && t < clip.end() {
                cuts.push(t);
            }
        }
    }
    cuts.sort();
    cuts.dedup();
    cuts
}

/// Cuts `clips[index]` at `cuts` (ascending song ticks; ones outside it are skipped); pieces after the first are
/// appended. Returns the indices of all pieces.
pub fn cut_clip_at(clips: &mut Vec<Clip>, index: usize, cuts: &[i64]) -> Vec<usize> {
    if index >= clips.len() {
        return vec![];
    }
    let mut pieces = vec![index];
    let mut current = index;
    for &t in cuts {
        let c = clips[current].clone();
        if t <= c.start || t >= c.end() {
            continue;
        }
        let mut left = c;
        let rest = split_clip(&mut left, t, 0);
        clips[current] = left;
        clips.push(rest);
        current = clips.len() - 1;
        pieces.push(current);
    }
    pieces
}

/// "Trim outside selection": the clip keeps only its part inside [from, to), cut at its edges.
/// False when nothing changed.
pub fn trim_to_range(clip: &mut Clip, from: i64, to: i64) -> bool {
    if to <= from || clip.length <= 0 || clip.end() <= from || clip.start >= to || (clip.start >= from && clip.end() <= to) {
        return false;
    }
    if clip.start < from {
        let right = split_clip(clip, from, 0);
        *clip = right;
    }
    if clip.end() > to {
        let _right = split_clip(clip, to, 0);
        // clip is now the left piece (inside selection)
    }
    true
}

/// "Full": the whole played part of the file.
pub fn full_window(span_frames: i64, per_tick: f64) -> ClipWindow {
    let length = if per_tick > 0.0 {
        ((span_frames as f64) / per_tick).round().max(1.0) as i64
    } else {
        1
    };
    ClipWindow { offset: 0, length }
}

/// The radio check: the region the clip plays now (offset and length within one tick), -1 = none ("Full").
pub fn current_region(windows: &[ClipWindow], clip: &Clip) -> i32 {
    for (i, w) in windows.iter().enumerate() {
        if (w.offset - clip.offset).abs() <= 1 && (w.length - clip.length).abs() <= 1 {
            return i as i32;
        }
    }
    -1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chop {
    pub text: &'static str,
    /// 0 = a bar, else ppq / beat_divisor ticks.
    pub beat_divisor: i32,
}

/// FL's Chop › "Time based" chops.
pub fn time_based_chops() -> Vec<Chop> {
    vec![
        Chop { text: "Chop in bars", beat_divisor: 0 },
        Chop { text: "Chop in beats", beat_divisor: 1 },
        Chop { text: "Chop in half beats", beat_divisor: 2 },
        Chop { text: "Chop in quarter beats", beat_divisor: 4 },
        Chop { text: "Chop in 8th beats", beat_divisor: 8 },
        Chop { text: "Chop in 16th beats", beat_divisor: 16 },
        Chop { text: "Chop in 32nd beats", beat_divisor: 32 },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::clip::{Clip, ClipKind};

    fn audio_clip(start: i64, offset: i64, length: i64) -> Clip {
        let mut c = Clip::default();
        c.kind = ClipKind::Audio;
        c.start = start;
        c.offset = offset;
        c.length = length;
        c
    }

    #[test]
    fn fl_menu_has_expected_shape() {
        let m = fl();
        assert_eq!(m.first().unwrap().text, "Audio clip");
        assert!(m.iter().any(|e| e.kind == Kind::ColumnBreak));
        assert!(m.iter().any(|e| e.text == "Crossfade with" && e.mnemonic == 'f'));
        let crossfade = m.iter().find(|e| e.text == "Crossfade selected").unwrap();
        assert!(crossfade.conditional);
    }

    #[test]
    fn shown_filters_missing_and_conditional() {
        let base = shown(false, false);
        assert!(base.iter().all(|e| e.have != Have::Missing));
        assert!(base.iter().all(|e| !e.conditional));
        // Crossfade with is a normal entry (the greyed flag only hides greyedOnly ones, and fl() has none)
        assert!(base.iter().any(|e| e.text == "Crossfade with"));
        assert!(!base.iter().any(|e| e.text == "Crossfade selected"));
        let with_xfade = shown(true, false);
        assert!(with_xfade.iter().any(|e| e.text == "Crossfade with"));
        let with_sel = shown(false, true);
        assert!(with_sel.iter().any(|e| e.text == "Crossfade selected"));
    }

    #[test]
    fn fade_curve_has_declicker_and_curve_shape() {
        let m = fade_curve();
        assert!(m.iter().any(|e| e.text == "Manual" && e.have == Have::GreyedOnly));
        assert!(m.iter().any(|e| e.kind == Kind::Header && e.text == "Declicker"));
        assert!(m.iter().any(|e| e.kind == Kind::Header && e.text == "Curve shape"));
        assert!(m.iter().any(|e| e.text == "Smooth curve"));
    }

    #[test]
    fn lynx_extras_contains_key_actions() {
        let e = lynx_extras();
        assert_eq!(e.first().copied(), Some("Color palette"));
        assert!(e.contains(&"Split here"));
        assert!(e.contains(&"Paste here"));
    }

    #[test]
    fn sample_regions_from_markers() {
        let r = sample_regions(vec![100, 0, 50, 50], 200);
        assert_eq!(r, vec![Region { first: 0, end: 50 }, Region { first: 50, end: 100 }, Region { first: 100, end: 200 }]);
        assert!(sample_regions(vec![], 200).is_empty());
    }

    #[test]
    fn region_window_maps_frames_to_ticks() {
        let w = region_window(Region { first: 100, end: 200 }, 0, 400, 10.0).unwrap();
        assert_eq!(w, ClipWindow { offset: 10, length: 10 });
        assert_eq!(region_window(Region { first: 0, end: 10 }, 0, 10, 0.0), None);
        // region outside span gives no window
        assert_eq!(region_window(Region { first: 0, end: 10 }, 100, 50, 10.0), None);
    }

    #[test]
    fn full_window_and_current_region() {
        let w = full_window(44100, 100.0);
        assert_eq!(w.offset, 0);
        assert_eq!(w.length, 441);
        let clip = audio_clip(0, 10, 10);
        let windows = vec![ClipWindow { offset: 0, length: 10 }, ClipWindow { offset: 10, length: 10 }];
        assert_eq!(current_region(&windows, &clip), 1);
        assert_eq!(current_region(&windows, &audio_clip(0, 5, 10)), -1);
    }

    #[test]
    fn region_cuts_inside_clip() {
        let clip = audio_clip(100, 0, 100);
        let windows = vec![ClipWindow { offset: 0, length: 25 }, ClipWindow { offset: 25, length: 25 }];
        // edges: 0,25,25,50 -> cuts inside (100,200) are 125,150
        assert_eq!(region_cuts(&windows, &clip), vec![125, 150]);
    }

    #[test]
    fn cut_clip_at_splits_in_order() {
        let mut clips = vec![audio_clip(0, 0, 100)];
        let pieces = cut_clip_at(&mut clips, 0, &[20, 50, 200]);
        assert_eq!(pieces, vec![0, 1, 2]);
        assert_eq!(clips.len(), 3);
        assert_eq!((clips[0].start, clips[0].length), (0, 20));
        assert_eq!((clips[1].start, clips[1].length), (20, 30));
        assert_eq!((clips[2].start, clips[2].length), (50, 50));
        // offsets advance
        assert_eq!(clips[0].offset, 0);
        assert_eq!(clips[1].offset, 20);
        assert_eq!(clips[2].offset, 50);
    }

    #[test]
    fn trim_to_range_trims_edges() {
        let mut c = audio_clip(10, 0, 100); // 10..110
        assert!(trim_to_range(&mut c, 30, 80));
        assert_eq!(c.start, 30);
        assert_eq!(c.end(), 80);
        assert_eq!(c.offset, 20); // moved by 20
        // no-op cases
        let mut c2 = audio_clip(10, 0, 100);
        assert!(!trim_to_range(&mut c2, 0, 200));
        assert!(!trim_to_range(&mut c2, 50, 50));
    }

    #[test]
    fn time_based_chops_order() {
        let c = time_based_chops();
        assert_eq!(c.len(), 7);
        assert_eq!(c[0].text, "Chop in bars");
        assert_eq!(c[0].beat_divisor, 0);
        assert_eq!(c[6].beat_divisor, 32);
    }

    /// Derived from `tests/FlClip190dzTests.inc` (`flclip190dz_menu_model_is_fl_order_and_sections`).
    #[test]
    fn flclip190dz_menu_model_is_fl_order_and_sections() {
        fn texts(entries: &[Entry]) -> Vec<String> {
            entries
                .iter()
                .map(|e| match e.kind {
                    Kind::Separator => "-".into(),
                    Kind::ColumnBreak => "||".into(),
                    Kind::Header => format!("[{}]", e.text),
                    Kind::Submenu => format!("{} >", e.text),
                    Kind::Check => format!("(v) {}", e.text),
                    Kind::Item => e.text.clone(),
                })
                .collect()
        }

        let fl_expected = vec![
            "[Audio clip]", "Preview", "-", "(v) Muted", "-", "Rename and color...", "Change color...", "Random color",
            "Change icon...", "-", "Select source channel >", "Channel settings", "Make unique", "Select all similar clips",
            "Delete", "-", "Properties...", "[Region]", "Select region >", "Chop >", "||", "[Sample]",
            "Make unique as sample", "Edit sample", "Pitch-correct sample", "Time-warp sample", "Extract stems from sample",
            "Deverb", "Detect tempo", "Fit to tempo", "[Automation]", "Automate >", "Crossfade with >", "[Fades]",
            "Reset fades", "Crossfade selected", "Fade in curve >", "Fade out curve >",
        ];
        let fl_menu = fl();
        assert_eq!(texts(&fl_menu), fl_expected);
        assert_eq!(fl_menu.iter().filter(|e| e.kind == Kind::ColumnBreak).count(), 1);
        for e in &fl_menu {
            if e.text == "Properties..." {
                assert_eq!(e.mnemonic, 'o');
            }
            if e.text == "Make unique as sample" {
                assert_eq!(e.mnemonic, 'u');
            }
            if e.text == "Crossfade with" {
                assert_eq!(e.mnemonic, 'f');
            }
        }

        let usual = vec![
            "[Audio clip]", "Preview", "-", "(v) Muted", "-", "Rename and color...", "Change color...", "Random color",
            "Change icon...", "-", "Select source channel >", "Channel settings", "Make unique", "Select all similar clips",
            "Delete", "-", "Properties...", "[Region]", "Select region >", "Chop >", "||", "[Sample]",
            "Make unique as sample", "Edit sample", "Pitch-correct sample", "Time-warp sample", "Extract stems from sample",
            "Deverb", "Detect tempo", "Fit to tempo", "[Automation]", "Automate >", "Crossfade with >", "[Fades]",
            "Reset fades", "Fade in curve >", "Fade out curve >",
        ];
        assert_eq!(texts(&shown(true, false)), usual);
        let mut overlapped = usual.clone();
        let pos = overlapped.iter().position(|s| *s == "Fade in curve >").unwrap();
        overlapped.insert(pos, "Crossfade selected");
        assert_eq!(texts(&shown(false, true)), overlapped);
        assert!(shown(true, true).iter().all(|e| e.have != Have::Missing));

        let extras = lynx_extras();
        assert_eq!(extras.len(), 21);
        assert_eq!(extras[2], "Split at silence...");
        assert_eq!(extras.first().copied(), Some("Color palette"));
        assert_eq!(extras.last().copied(), Some("Paste here"));
        for &x in &extras {
            assert!(!fl_expected.iter().any(|f| *f == x || *f == format!("{x} >")));
        }

        let chops = time_based_chops();
        assert_eq!(chops.len(), 7);
        assert_eq!(chops[0].text, "Chop in bars");
        assert_eq!(chops[6].text, "Chop in 32nd beats");
        assert_eq!((chops[0].beat_divisor, chops[1].beat_divisor, chops[6].beat_divisor), (0, 1, 32));
    }

    /// Derived from `tests/FlClip190dzTests.inc` (`flclip190dz_select_region_windows`).
    #[test]
    fn flclip190dz_select_region_windows() {
        let regions = sample_regions(vec![30000, 0, 10000, 10000, 90000], 40000);
        assert_eq!(
            regions,
            vec![
                Region { first: 0, end: 10000 },
                Region { first: 10000, end: 30000 },
                Region { first: 30000, end: 40000 },
            ]
        );
        assert!(sample_regions(vec![], 40000).is_empty());

        let w = region_window(Region { first: 10000, end: 30000 }, 5000, 35000, 10.0).unwrap();
        assert_eq!(w, ClipWindow { offset: 500, length: 2000 });
        assert_eq!(region_window(Region { first: 0, end: 4000 }, 5000, 35000, 10.0), None);
        assert_eq!(full_window(35000, 10.0), ClipWindow { offset: 0, length: 3500 });

        let windows = vec![ClipWindow { offset: 0, length: 500 }, ClipWindow { offset: 500, length: 2000 }];
        assert_eq!(current_region(&windows, &audio_clip(0, 500, 2001)), 1);
        assert_eq!(current_region(&windows, &audio_clip(0, 500, 3500)), -1);
    }

    /// Derived from `tests/FlFacts190gwTests.inc` (`flfacts190gw_clip_menu_items`): the items LYNX performs.
    #[test]
    fn flfacts190gw_clip_menu_items() {
        let all = shown(false, false);
        let has = |text: &str| all.iter().any(|e| e.text == text);
        assert!(has("Pitch-correct sample") && has("Time-warp sample") && has("Crossfade with") && has("Deverb"));
    }

    /// Derived from `tests/FlFix190eyTests.inc` (`flfix190ey_fade_curve_submenu_is_fls`).
    #[test]
    fn flfix190ey_fade_curve_submenu_is_fls() {
        let texts: Vec<String> = fade_curve()
            .iter()
            .map(|e| match e.kind {
                Kind::Header => format!("[{}]", e.text),
                Kind::Check => format!("(v) {}", e.text),
                _ => e.text.clone(),
            })
            .collect();
        assert_eq!(
            texts,
            vec![
                "Reset",
                "Normalize",
                "Normalize selection as a group",
                "Create crossfade",
                "(v) Manual",
                "[Declicker]",
                "(v) Automatic",
                "(v) Disabled",
                "(v) Enabled",
                "[Curve shape]",
                "(v) Smooth curve",
                "(v) Single curve",
            ]
        );
        // the clip menu shows both submenus
        let curves = shown(true, false).iter().filter(|e| e.text == "Fade in curve" || e.text == "Fade out curve").count();
        assert_eq!(curves, 2);
    }

    /// Derived from `tests/Ara190kxTests.inc` (`ara190kx_ids_tempo_and_menu`), `tests/Poly2Midi190ljTests.inc`
    /// (`poly190lj_clip_menu_lists_the_polyphonic_item`) and `tests/PolyEdit190lkTests.inc`
    /// (`polyedit190lk_saved_model_round_trip`): LYNX's extras list its editors, FL's list never does.
    #[test]
    fn lynx_editors_are_extras_never_fl_items() {
        let extras = lynx_extras();
        let fl_entries = fl();
        let fl_texts: Vec<&str> = fl_entries.iter().map(|e| e.text.as_str()).collect();
        assert!(extras.contains(&"Edit in ARA plugin"));
        let at = extras.iter().position(|e| *e == "Convert to MIDI (polyphonic)...").unwrap();
        assert!(at > 0 && extras[at - 1] == "Convert to MIDI");
        assert!(extras.contains(&"Edit notes (polyphonic)..."));
        for text in ["Edit in ARA plugin", "Convert to MIDI (polyphonic)...", "Edit notes (polyphonic)..."] {
            assert!(!fl_texts.contains(&text), "{text}");
        }
    }

    /// Derived from `tests/QuickWins190vtTests.inc` (`quickwins190vt_chop_into_regions_and_trim`).
    #[test]
    fn quickwins190vt_chop_into_regions_and_trim() {
        let ppq = lynx_core::song::meter::PPQ;
        let c = audio_clip(10 * ppq, 0, 16 * ppq);
        let windows = vec![
            ClipWindow { offset: 2 * ppq, length: 4 * ppq },
            ClipWindow { offset: 6 * ppq, length: 2 * ppq },
            ClipWindow { offset: 8 * ppq, length: 4 * ppq },
            ClipWindow { offset: 20 * ppq, length: 4 * ppq },
        ];
        let cuts = region_cuts(&windows, &c);
        assert_eq!(cuts, vec![12 * ppq, 16 * ppq, 18 * ppq, 22 * ppq]);

        let mut clips = vec![c.clone()];
        let pieces = cut_clip_at(&mut clips, 0, &cuts);
        assert_eq!(pieces.len(), 5);
        assert_eq!(clips.len(), 5);
        assert_eq!((clips[0].start, clips[0].end()), (10 * ppq, 12 * ppq));
        assert_eq!((clips[1].start, clips[1].offset, clips[1].end()), (12 * ppq, 2 * ppq, 16 * ppq));
        assert_eq!((clips[4].start, clips[4].end(), clips[4].offset), (22 * ppq, 26 * ppq, 12 * ppq));

        let mut later = c.clone();
        later.offset = 6 * ppq;
        assert_eq!(region_cuts(&windows, &later), vec![12 * ppq, 16 * ppq, 24 * ppq]);
        assert!(region_cuts(&[], &c).is_empty());

        let mut t = c.clone();
        assert!(trim_to_range(&mut t, 12 * ppq, 20 * ppq));
        assert_eq!((t.start, t.length, t.offset), (12 * ppq, 8 * ppq, 2 * ppq));

        let mut inside = c.clone();
        assert!(!trim_to_range(&mut inside, 0, 40 * ppq));
        assert_eq!((inside.start, inside.length), (c.start, c.length));

        let mut away = c.clone();
        assert!(!trim_to_range(&mut away, 40 * ppq, 50 * ppq));
        assert_eq!(away.length, c.length);

        let mut head = c;
        assert!(trim_to_range(&mut head, 0, 14 * ppq));
        assert_eq!((head.start, head.length, head.offset), (10 * ppq, 4 * ppq, 0));
    }
}
