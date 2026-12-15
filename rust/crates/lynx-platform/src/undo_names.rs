//! Port of `src/core/UndoNames.h`: undo step names per layout.
//!
//! The Pattern layout shows FL Studio 2026's names, the Clip-launch layout shows Ableton Live 12's,
//! and the Simple layout keeps LYNX's own translated names. FL's and Live's names stay in English
//! in every language, as both apps show them.

use lynx_core::layoutstyle;

macro_rules! actions {
    ($($name:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u16)]
        pub enum Action {
            None = 0,
            $($name,)*
            Count,
        }

        impl Action {
            /// Every value but the `Count` sentinel, in declaration order.
            pub const ALL: &'static [Action] = &[Action::None, $(Action::$name,)* Action::Count];
        }
    };
}

actions!(
    ClipAdd, ClipMove, ClipShift, ClipResize,
    ClipDelete, ClipMute, ClipFade, ClipEdit,
    ClipSlice, ClipPaste, ClipUnique, ClipRename,
    TrackName, TrackMuteSolo, TrackInsert, TrackDelete,
    TrackMove, TrackHeight, TrackEdit, MarkerAdd,
    MarkerDelete, MarkerMove, MarkerEdit, TimeSelection,
    ArrangementAdd, ArrangementDelete, ArrangementEdit, NoteAdd,
    NoteMove, NoteResize, NoteDelete, NoteTranspose,
    NoteShift, NoteVelocity, NoteVelocityUp, NoteVelocityDown,
    NoteQuantize, NoteProperties, NoteMute, NotePaste,
    NoteEdit, NoteQuantizeFull, NoteChop, NoteGlue,
    NoteRandomize, NoteClone, StepEdit, EventEdit,
    PatternAdd, PatternClone, PatternDelete, PatternName,
    PatternLength, PatternLoop, PatternMove, PatternSelect,
    PatternMarkers, PatternSlice, ChannelAdd, ChannelClone,
    ChannelDelete, ChannelMove, ChannelName, ChannelMute,
    ChannelVolume, ChannelPan, ChannelSample, ChannelReplace,
    ChannelEdit, ChannelRoute, ChannelDeleteOne, InsertAdd,
    InsertRemove, InsertMove, InsertName, InsertVolume,
    InsertPan, InsertMute, InsertRouting, InsertLatency,
    InsertEdit, EffectAdd, EffectRemove, EffectMove,
    EffectReplace, EffectTweak, EffectsSwitch, InsertState,
    PresetStep, PresetSelect, PointAdd, PointDelete,
    PointMove, PointTension, PointCurve, AutomationEdit,
    Tempo, Swing, TimeSignature, MasterPitch,
    ProjectInfo, SongMode, BlocksEdit, CompEdit,
    Edit, Start,
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Names {
    /// FL 2026, lowercase as its Edit menu shows it; may hold `{0}`.
    pub fl: &'static str,
    /// Live 12, as its Edit menu shows it; may hold `{0}`; none: LYNX's name.
    pub live: Option<&'static str>,
}

/// The names of an action. `{0}` stands for the change's argument where the name has it.
/// "c" in the C++ marks a name seen in the app, "p" one read in FL's string pool.
pub fn names(a: Action) -> Names {
    use Action::*;
    match a {
        None | Edit | Count => {}
        Action::ClipAdd => return Names { fl: "playlist add clip", live: Some("Insert Clip") },
        Action::ClipMove => return Names { fl: "playlist move clip", live: Some("Drop Clip(s)") },
        Action::ClipShift => return Names { fl: "playlist shift clip", live: Some("Drop Clip(s)") },
        Action::ClipResize => return Names { fl: "playlist resize clip", live: Some("Change Clip Length") },
        Action::ClipDelete => return Names { fl: "playlist delete clip", live: Some("Delete Clip(s)") },
        Action::ClipMute => return Names { fl: "mute/unmute clip", live: Some("Change \"Clip Activator\"") },
        Action::ClipFade => return Names { fl: "edit clip fade", live: Some("Change Fade") },
        Action::ClipEdit => return Names { fl: "edit properties", live: Some("Change Value") },
        Action::ClipSlice => return Names { fl: "playlist slice clip", live: Some("Split") },
        Action::ClipPaste => return Names { fl: "playlist paste", live: Some("Paste Clip(s)") },
        Action::ClipUnique => return Names { fl: "make clip unique", live: Some("Change Value") },
        Action::ClipRename => return Names { fl: "edit properties", live: Some("Change Value") },
        Action::TrackName => return Names { fl: "name/color/icon playlist track(s)", live: Some("Change \"Track Name\"") },
        Action::TrackMuteSolo => return Names { fl: "mute/unmute/solo playlist track(s)", live: Some("Change \"Speaker On\"") },
        Action::TrackInsert => return Names { fl: "insert playlist track(s)", live: Some("Insert Audio Track") },
        Action::TrackDelete => return Names { fl: "delete playlist track(s)", live: Some("Delete Track(s)") },
        Action::TrackMove => return Names { fl: "move playlist track(s)", live: Some("Move Track(s)") },
        Action::TrackHeight => return Names { fl: "resize", live: Some("Change Track Height") },
        Action::TrackEdit => return Names { fl: "reset playlist track(s)", live: Some("Change Value") },
        Action::MarkerAdd => return Names { fl: "playlist add marker", live: Some("Add Locator") },
        Action::MarkerDelete => return Names { fl: "delete marker", live: Some("Delete Locator") },
        Action::MarkerMove => return Names { fl: "move marker", live: Some("Move Locator") },
        Action::MarkerEdit => return Names { fl: "marker edit", live: Some("Change Value") },
        Action::TimeSelection => return Names { fl: "playlist selection", live: Some("Change Loop") },
        Action::ArrangementAdd => return Names { fl: "add playlist arrangement", live: Some("Insert Scene") },
        Action::ArrangementDelete => return Names { fl: "delete playlist arrangement", live: Some("Delete Scene(s)") },
        Action::ArrangementEdit => return Names { fl: "rename playlist arrangement", live: Some("Change Value") },
        Action::NoteAdd => return Names { fl: "piano roll add note", live: Some("Draw Notes") },
        Action::NoteMove => return Names { fl: "piano roll move note", live: Some("Move Notes") },
        Action::NoteResize => return Names { fl: "piano roll resize note", live: Some("Modify Note Lengths") },
        Action::NoteDelete => return Names { fl: "piano roll delete note", live: Some("Delete Notes") },
        Action::NoteTranspose => return Names { fl: "piano roll transpose note", live: Some("Move Notes") },
        Action::NoteShift => return Names { fl: "piano roll shift note", live: Some("Move Notes") },
        Action::NoteVelocity => return Names { fl: "velocity edit", live: Some("Change Velocity") },
        Action::NoteVelocityUp => return Names { fl: "piano roll increase velocity", live: Some("Change Velocity") },
        Action::NoteVelocityDown => return Names { fl: "piano roll decrease velocity", live: Some("Change Velocity") },
        Action::NoteQuantize => return Names { fl: "piano roll quick quantize", live: Some("Quantize") },
        Action::NoteProperties => return Names { fl: "piano roll note properties edit", live: Some("Change Note(s)") },
        Action::NoteMute => return Names { fl: "piano roll mute note", live: Some("Deactivate Note(s)") },
        Action::NotePaste => return Names { fl: "piano roll paste", live: Some("Paste") },
        Action::NoteQuantizeFull => return Names { fl: "piano roll quantize", live: Some("Quantize") },
        Action::NoteChop => return Names { fl: "piano roll chopping", live: Some("Split") },
        Action::NoteGlue => return Names { fl: "piano roll glue", live: Some("Consolidate") },
        Action::NoteRandomize => return Names { fl: "piano roll randomize", live: Some("Change Note(s)") },
        Action::NoteClone => return Names { fl: "piano roll clone note", live: Some("Duplicate") },
        Action::NoteEdit => return Names { fl: "piano roll edit note", live: Some("Change Note(s)") },
        Action::StepEdit => return Names { fl: "step seq edit", live: Some("Draw Notes") },
        Action::EventEdit => return Names { fl: "event edit", live: Some("Change Envelope") },
        Action::PatternAdd => return Names { fl: "insert pattern", live: Some("Insert MIDI Clip") },
        Action::PatternClone => return Names { fl: "clone pattern(s)", live: Some("Duplicate Clip(s)") },
        Action::PatternDelete => return Names { fl: "delete pattern(s)", live: Some("Delete Clip(s)") },
        Action::PatternName => return Names { fl: "rename/color pattern(s)", live: Some("Change Value") },
        Action::PatternLength => return Names { fl: "pattern length", live: Some("Change Loop Length") },
        Action::PatternLoop => return Names { fl: "set pattern loop mode", live: Some("Change \"Loop\"") },
        Action::PatternMove => return Names { fl: "move pattern(s)", live: Some("Drop Clip(s)") },
        Action::PatternSelect => return Names { fl: "select pattern", live: Some("Select Clip") },
        Action::PatternMarkers => return Names { fl: "marker edit", live: Some("Change Value") },
        Action::PatternSlice => return Names { fl: "slice", live: Some("Split") },
        Action::ChannelAdd => return Names { fl: "insert channel", live: Some("Insert MIDI Track") },
        Action::ChannelClone => return Names { fl: "clone channel(s)", live: Some("Duplicate") },
        Action::ChannelDelete => return Names { fl: "delete channels", live: Some("Delete Track(s)") },
        Action::ChannelMove => return Names { fl: "move channels", live: Some("Move Track(s)") },
        Action::ChannelName => return Names { fl: "name/color/icon channel(s)", live: Some("Change \"Track Name\"") },
        Action::ChannelMute => return Names { fl: "knob tweak (Mute / solo)", live: Some("Change \"Speaker On\"") },
        Action::ChannelVolume => return Names { fl: "knob tweak (Channel volume)", live: Some("Change \"Track Volume\"") },
        Action::ChannelPan => return Names { fl: "knob tweak (Channel panning)", live: Some("Change \"Track Panning\"") },
        Action::ChannelSample => return Names { fl: "load channel sample", live: Some("Replace Sample") },
        Action::ChannelReplace => return Names { fl: "replace channel", live: Some("Replace Device") },
        Action::ChannelEdit => return Names { fl: "knob tweak", live: Some("Change Value") },
        Action::ChannelDeleteOne => return Names { fl: "delete channel {0}", live: Some("Delete Track(s)") },
        Action::ChannelRoute => return Names { fl: "knob tweak (Target mixer track)", live: Some("Change Output Routing") },
        Action::InsertAdd => return Names { fl: "insert mixer track(s)", live: Some("Insert Return Track") },
        Action::InsertRemove => return Names { fl: "reset mixer track(s)", live: Some("Delete Track(s)") },
        Action::InsertMove => return Names { fl: "move mixer track(s)", live: Some("Move Track(s)") },
        Action::InsertName => return Names { fl: "name/color/icon mixer track(s)", live: Some("Change \"Track Name\"") },
        Action::InsertVolume => return Names { fl: "knob tweak ({0} - Volume)", live: Some("Change \"Track Volume\"") },
        Action::InsertPan => return Names { fl: "knob tweak ({0} - Panning)", live: Some("Change \"Track Panning\"") },
        Action::InsertMute => return Names { fl: "mixer track mute / solo", live: Some("Change \"Speaker On\"") },
        Action::InsertRouting => return Names { fl: "mixer track(s) routing", live: Some("Change Output Routing") },
        Action::InsertLatency => return Names { fl: "set mixer track latency", live: Some("Change \"Track Delay\"") },
        Action::InsertEdit => return Names { fl: "knob tweak ({0})", live: Some("Change Value") },
        Action::EffectAdd => return Names { fl: "insert effect plugin", live: Some("Insert Device") },
        Action::EffectRemove => return Names { fl: "remove effect plugin", live: Some("Delete Device(s)") },
        Action::EffectMove => return Names { fl: "move effect plugin", live: Some("Move Device") },
        Action::EffectReplace => return Names { fl: "replace effect plugin", live: Some("Replace Device") },
        Action::EffectTweak => return Names { fl: "knob tweak ({0})", live: Some("Change Value") },
        Action::EffectsSwitch => return Names { fl: "enable/disable effect plugins", live: Some("Change \"Device On\"") },
        Action::InsertState => return Names { fl: "load mixer state", live: Some("Paste") },
        Action::PresetStep => return Names { fl: "next/previous preset", live: Some("Replace Device") },
        Action::PresetSelect => return Names { fl: "select preset", live: Some("Replace Device") },
        Action::PointAdd => return Names { fl: "automation add point", live: Some("Insert Breakpoint") },
        Action::PointDelete => return Names { fl: "automation delete point", live: Some("Delete Breakpoint") },
        Action::PointMove => return Names { fl: "automation move point", live: Some("Move Breakpoint") },
        Action::PointTension => return Names { fl: "automation move tension", live: Some("Change Curve") },
        Action::PointCurve => return Names { fl: "automation change point curve", live: Some("Change Curve") },
        Action::AutomationEdit => return Names { fl: "automation", live: Some("Change Envelope") },
        Action::Tempo => return Names { fl: "knob tweak (Tempo)", live: Some("Change \"Song Tempo\"") },
        Action::Swing => return Names { fl: "knob tweak (Main swing)", live: Some("Change \"Global Groove Amount\"") },
        Action::TimeSignature => return Names { fl: "time signature", live: Some("Change Time Signature") },
        Action::MasterPitch => return Names { fl: "knob tweak (Main pitch)", live: Some("Change Value") },
        Action::ProjectInfo => return Names { fl: "edit properties", live: Some("Change Value") },
        Action::SongMode => return Names { fl: "pattern/song mode", live: Some("Change Value") },
        Action::BlocksEdit => return Names { fl: "pattern", live: Some("Change Value") },
        Action::CompEdit => return Names { fl: "playlist", live: Some("Drop Clip(s)") },
        Action::Start => return Names { fl: "last reset", live: std::option::Option::None },
    }
    Names { fl: "edit", live: Some("Change Value") }
}

/// The name an undo step shows in the layout `style`, in its app's own form: FL's lowercase in a
/// menu ("Undo playlist move clip"), capitalised in a list (the History: "Playlist move clip");
/// Live's as it is. Empty in the Simple layout (the caller shows LYNX's translated name), and for
/// [`Action::None`]. `arg` replaces `{0}`.
pub fn in_layout(action: Action, arg: &str, style: layoutstyle::Style, list: bool) -> String {
    if style == layoutstyle::Style::Simple || action == Action::None {
        return String::new();
    }
    let n = names(action);
    let name = if style == layoutstyle::Style::ClipLaunch { n.live } else { Some(n.fl) };
    let Some(name) = name else { return String::new() };
    let mut text = name.replacen("{0}", arg, 1);
    // FL's History row: the whole name in lower case, its first letter capitalised
    if list && style == layoutstyle::Style::Pattern && !text.is_empty() {
        text = text.to_ascii_lowercase();
        if text.as_bytes()[0].is_ascii_lowercase() {
            let first = text[..1].to_ascii_uppercase();
            text.replace_range(..1, &first);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use layoutstyle::Style;

    #[test]
    fn details190td_every_action_has_fl_and_live_names() {
        let all = Action::ALL;
        for &a in &all[1..all.len() - 1] {
            let n = names(a);
            assert!(n.fl.len() > 2);
            // FL's Edit menu shows its names in lowercase: only the {0} argument may hold capitals
            let mut text = n.fl.to_owned();
            if let Some(at) = text.find("({0}") {
                text.truncate(at);
            }
            for c in text.chars() {
                assert!(!c.is_ascii_uppercase() || text.contains('('));
            }
            if a != Action::Start {
                // (Live capitalises: "Drop Clip(s)")
                let live = n.live.expect("Live has a name");
                assert!(live.as_bytes()[0].is_ascii_uppercase());
            }
        }
        // the captured ones, verbatim
        assert_eq!(names(Action::ClipMove).fl, "playlist move clip");
        assert_eq!(names(Action::ClipMove).live, Some("Drop Clip(s)"));
        assert_eq!(names(Action::ClipDelete).fl, "playlist delete clip");
        assert_eq!(names(Action::ClipDelete).live, Some("Delete Clip(s)"));
        assert_eq!(names(Action::NoteAdd).fl, "piano roll add note");
        assert_eq!(names(Action::TrackName).fl, "name/color/icon playlist track(s)");
        assert_eq!(names(Action::InsertVolume).live, Some("Change \"Track Volume\""));
        assert_eq!(names(Action::StepEdit).fl, "step seq edit");
        assert_eq!(names(Action::Tempo).fl, "knob tweak (Tempo)");
        // the forms: lowercase in a menu, capitalised in a list (FL's History: "Playlist move clip"), Live's as is
        assert_eq!(in_layout(Action::ClipMove, "", Style::Pattern, false), "playlist move clip");
        assert_eq!(in_layout(Action::ClipMove, "", Style::Pattern, true), "Playlist move clip");
        assert_eq!(in_layout(Action::ClipMove, "", Style::ClipLaunch, true), "Drop Clip(s)");
        // (LYNX's own, translated)
        assert!(in_layout(Action::ClipMove, "", Style::Simple, true).is_empty());
        assert!(in_layout(Action::None, "", Style::Pattern, true).is_empty());
        assert_eq!(in_layout(Action::InsertVolume, "KICK", Style::Pattern, false), "knob tweak (KICK - Volume)");
        assert_eq!(in_layout(Action::Start, "", Style::Pattern, true), "Last reset");
        assert!(in_layout(Action::Start, "", Style::ClipLaunch, true).is_empty());
    }

    #[test]
    fn presets190tn_fl_names_of_the_undo_steps() {
        // FL 2026's Edit menu after the wrapper's arrows and after a pick from its list
        assert_eq!(names(Action::PresetStep).fl, "next/previous preset");
        assert_eq!(names(Action::PresetSelect).fl, "select preset");
        assert_eq!(in_layout(Action::PresetStep, "", Style::Pattern, false), "next/previous preset");
        assert_eq!(in_layout(Action::PresetSelect, "", Style::Pattern, true), "Select preset");
    }

    #[test]
    fn tempo190tv_history_rows() {
        assert_eq!(in_layout(Action::Tempo, "", Style::Pattern, true), "Knob tweak (tempo)");
        assert_eq!(in_layout(Action::ChannelRoute, "", Style::Pattern, true), "Knob tweak (target mixer track)");
        assert_eq!(in_layout(Action::InsertVolume, "KICK", Style::Pattern, true), "Knob tweak (kick - volume)");
        assert_eq!(in_layout(Action::InsertVolume, "KICK", Style::Pattern, false), "knob tweak (KICK - Volume)");
        assert_eq!(in_layout(Action::Start, "", Style::Pattern, true), "Last reset");
    }

    #[test]
    fn slotcopy190ua_names_of_the_two_drops() {
        // FL's History names of the two drops
        assert_eq!(names(Action::EffectAdd).fl, "insert effect plugin");
        assert_eq!(names(Action::EffectReplace).fl, "replace effect plugin");
        assert_eq!(names(Action::InsertState).fl, "load mixer state");
    }
}
