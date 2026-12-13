//! Undo step names per layout. Port of `core/UndoNames.h`.
//!
//! The Pattern layout shows FL Studio 2026's names, the Clip-launch layout Ableton Live 12's, and
//! the Simple layout keeps LYNX's own names (History's describeChange). FL's and Live's names stay
//! in English in every language; LYNX's are translated.

use crate::layoutstyle::Style;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u16)]
pub enum Action {
    #[default]
    None = 0,
    // Playlist clips
    ClipAdd,
    ClipMove,
    ClipShift,
    ClipResize,
    ClipDelete,
    ClipMute,
    ClipFade,
    ClipEdit,
    ClipSlice,
    ClipPaste,
    ClipUnique,
    ClipRename,
    // Playlist tracks
    TrackName,
    TrackMuteSolo,
    TrackInsert,
    TrackDelete,
    TrackMove,
    TrackHeight,
    TrackEdit,
    // markers, time selection, arrangements
    MarkerAdd,
    MarkerDelete,
    MarkerMove,
    MarkerEdit,
    TimeSelection,
    ArrangementAdd,
    ArrangementDelete,
    ArrangementEdit,
    // Piano roll
    NoteAdd,
    NoteMove,
    NoteResize,
    NoteDelete,
    NoteTranspose,
    NoteShift,
    NoteVelocity,
    NoteVelocityUp,
    NoteVelocityDown,
    NoteQuantize,
    NoteProperties,
    NoteMute,
    NotePaste,
    NoteEdit,
    NoteQuantizeFull,
    NoteChop,
    NoteGlue,
    NoteRandomize,
    NoteClone,
    // Channel rack steps and pattern events
    StepEdit,
    EventEdit,
    // patterns
    PatternAdd,
    PatternClone,
    PatternDelete,
    PatternName,
    PatternLength,
    PatternLoop,
    PatternMove,
    PatternSelect,
    PatternMarkers,
    PatternSlice,
    // channels
    ChannelAdd,
    ChannelClone,
    ChannelDelete,
    ChannelMove,
    ChannelName,
    ChannelMute,
    ChannelVolume,
    ChannelPan,
    ChannelSample,
    ChannelReplace,
    ChannelEdit,
    ChannelDeleteOne,
    ChannelRoute,
    // mixer
    InsertAdd,
    InsertRemove,
    InsertMove,
    InsertName,
    InsertVolume,
    InsertPan,
    InsertMute,
    InsertRouting,
    InsertLatency,
    InsertEdit,
    EffectAdd,
    EffectRemove,
    EffectMove,
    EffectReplace,
    EffectTweak,
    EffectsSwitch,
    InsertState,
    PresetStep,
    PresetSelect,
    // automation clips
    PointAdd,
    PointDelete,
    PointMove,
    PointTension,
    PointCurve,
    AutomationEdit,
    // song
    Tempo,
    Swing,
    TimeSignature,
    MasterPitch,
    ProjectInfo,
    SongMode,
    // FL's legacy pattern blocks, comping
    BlocksEdit,
    CompEdit,
    Edit,  // anything else
    Start, // the History's first row (FL: "Last reset")
    Count,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Names {
    pub fl: &'static str,      // FL 2026, lowercase as its Edit menu shows it; may hold {0}
    pub live: Option<&'static str>, // Live 12; None: LYNX's name
}

const fn n(fl: &'static str, live: Option<&'static str>) -> Names {
    Names { fl, live }
}

// The names of an action. {0} stands for the argument where the name has it.
pub fn names(a: Action) -> Names {
    use Action::*;
    match a {
        None | Edit | Count => n("edit", Some("Change Value")),
        // clips
        ClipAdd => n("playlist add clip", Some("Insert Clip")),
        ClipMove => n("playlist move clip", Some("Drop Clip(s)")),
        ClipShift => n("playlist shift clip", Some("Drop Clip(s)")),
        ClipResize => n("playlist resize clip", Some("Change Clip Length")),
        ClipDelete => n("playlist delete clip", Some("Delete Clip(s)")),
        ClipMute => n("mute/unmute clip", Some("Change \"Clip Activator\"")),
        ClipFade => n("edit clip fade", Some("Change Fade")),
        ClipEdit => n("edit properties", Some("Change Value")),
        ClipSlice => n("playlist slice clip", Some("Split")),
        ClipPaste => n("playlist paste", Some("Paste Clip(s)")),
        ClipUnique => n("make clip unique", Some("Change Value")),
        ClipRename => n("edit properties", Some("Change Value")),
        // tracks
        TrackName => n("name/color/icon playlist track(s)", Some("Change \"Track Name\"")),
        TrackMuteSolo => n("mute/unmute/solo playlist track(s)", Some("Change \"Speaker On\"")),
        TrackInsert => n("insert playlist track(s)", Some("Insert Audio Track")),
        TrackDelete => n("delete playlist track(s)", Some("Delete Track(s)")),
        TrackMove => n("move playlist track(s)", Some("Move Track(s)")),
        TrackHeight => n("resize", Some("Change Track Height")),
        TrackEdit => n("reset playlist track(s)", Some("Change Value")),
        // markers
        MarkerAdd => n("playlist add marker", Some("Add Locator")),
        MarkerDelete => n("delete marker", Some("Delete Locator")),
        MarkerMove => n("move marker", Some("Move Locator")),
        MarkerEdit => n("marker edit", Some("Change Value")),
        TimeSelection => n("playlist selection", Some("Change Loop")),
        ArrangementAdd => n("add playlist arrangement", Some("Insert Scene")),
        ArrangementDelete => n("delete playlist arrangement", Some("Delete Scene(s)")),
        ArrangementEdit => n("rename playlist arrangement", Some("Change Value")),
        // notes
        NoteAdd => n("piano roll add note", Some("Draw Notes")),
        NoteMove => n("piano roll move note", Some("Move Notes")),
        NoteResize => n("piano roll resize note", Some("Modify Note Lengths")),
        NoteDelete => n("piano roll delete note", Some("Delete Notes")),
        NoteTranspose => n("piano roll transpose note", Some("Move Notes")),
        NoteShift => n("piano roll shift note", Some("Move Notes")),
        NoteVelocity => n("velocity edit", Some("Change Velocity")),
        NoteVelocityUp => n("piano roll increase velocity", Some("Change Velocity")),
        NoteVelocityDown => n("piano roll decrease velocity", Some("Change Velocity")),
        NoteQuantize => n("piano roll quick quantize", Some("Quantize")),
        NoteProperties => n("piano roll note properties edit", Some("Change Note(s)")),
        NoteMute => n("piano roll mute note", Some("Deactivate Note(s)")),
        NotePaste => n("piano roll paste", Some("Paste")),
        NoteQuantizeFull => n("piano roll quantize", Some("Quantize")),
        NoteChop => n("piano roll chopping", Some("Split")),
        NoteGlue => n("piano roll glue", Some("Consolidate")),
        NoteRandomize => n("piano roll randomize", Some("Change Note(s)")),
        NoteClone => n("piano roll clone note", Some("Duplicate")),
        NoteEdit => n("piano roll edit note", Some("Change Note(s)")),
        StepEdit => n("step seq edit", Some("Draw Notes")),
        EventEdit => n("event edit", Some("Change Envelope")),
        // patterns
        PatternAdd => n("insert pattern", Some("Insert MIDI Clip")),
        PatternClone => n("clone pattern(s)", Some("Duplicate Clip(s)")),
        PatternDelete => n("delete pattern(s)", Some("Delete Clip(s)")),
        PatternName => n("rename/color pattern(s)", Some("Change Value")),
        PatternLength => n("pattern length", Some("Change Loop Length")),
        PatternLoop => n("set pattern loop mode", Some("Change \"Loop\"")),
        PatternMove => n("move pattern(s)", Some("Drop Clip(s)")),
        PatternSelect => n("select pattern", Some("Select Clip")),
        PatternMarkers => n("marker edit", Some("Change Value")),
        PatternSlice => n("slice", Some("Split")),
        // channels
        ChannelAdd => n("insert channel", Some("Insert MIDI Track")),
        ChannelClone => n("clone channel(s)", Some("Duplicate")),
        ChannelDelete => n("delete channels", Some("Delete Track(s)")),
        ChannelMove => n("move channels", Some("Move Track(s)")),
        ChannelName => n("name/color/icon channel(s)", Some("Change \"Track Name\"")),
        ChannelMute => n("knob tweak (Mute / solo)", Some("Change \"Speaker On\"")),
        ChannelVolume => n("knob tweak (Channel volume)", Some("Change \"Track Volume\"")),
        ChannelPan => n("knob tweak (Channel panning)", Some("Change \"Track Panning\"")),
        ChannelSample => n("load channel sample", Some("Replace Sample")),
        ChannelReplace => n("replace channel", Some("Replace Device")),
        ChannelEdit => n("knob tweak", Some("Change Value")),
        ChannelDeleteOne => n("delete channel {0}", Some("Delete Track(s)")),
        ChannelRoute => n("knob tweak (Target mixer track)", Some("Change Output Routing")),
        // mixer
        InsertAdd => n("insert mixer track(s)", Some("Insert Return Track")),
        InsertRemove => n("reset mixer track(s)", Some("Delete Track(s)")),
        InsertMove => n("move mixer track(s)", Some("Move Track(s)")),
        InsertName => n("name/color/icon mixer track(s)", Some("Change \"Track Name\"")),
        InsertVolume => n("knob tweak ({0} - Volume)", Some("Change \"Track Volume\"")),
        InsertPan => n("knob tweak ({0} - Panning)", Some("Change \"Track Panning\"")),
        InsertMute => n("mixer track mute / solo", Some("Change \"Speaker On\"")),
        InsertRouting => n("mixer track(s) routing", Some("Change Output Routing")),
        InsertLatency => n("set mixer track latency", Some("Change \"Track Delay\"")),
        InsertEdit => n("knob tweak ({0})", Some("Change Value")),
        EffectAdd => n("insert effect plugin", Some("Insert Device")),
        EffectRemove => n("remove effect plugin", Some("Delete Device(s)")),
        EffectMove => n("move effect plugin", Some("Move Device")),
        EffectReplace => n("replace effect plugin", Some("Replace Device")),
        EffectTweak => n("knob tweak ({0})", Some("Change Value")),
        EffectsSwitch => n("enable/disable effect plugins", Some("Change \"Device On\"")),
        InsertState => n("load mixer state", Some("Paste")),
        PresetStep => n("next/previous preset", Some("Replace Device")),
        PresetSelect => n("select preset", Some("Replace Device")),
        // automation
        PointAdd => n("automation add point", Some("Insert Breakpoint")),
        PointDelete => n("automation delete point", Some("Delete Breakpoint")),
        PointMove => n("automation move point", Some("Move Breakpoint")),
        PointTension => n("automation move tension", Some("Change Curve")),
        PointCurve => n("automation change point curve", Some("Change Curve")),
        AutomationEdit => n("automation", Some("Change Envelope")),
        // song
        Tempo => n("knob tweak (Tempo)", Some("Change \"Song Tempo\"")),
        Swing => n("knob tweak (Main swing)", Some("Change \"Global Groove Amount\"")),
        TimeSignature => n("time signature", Some("Change Time Signature")),
        MasterPitch => n("knob tweak (Main pitch)", Some("Change Value")),
        ProjectInfo => n("edit properties", Some("Change Value")),
        SongMode => n("pattern/song mode", Some("Change Value")),
        BlocksEdit => n("pattern", Some("Change Value")),
        CompEdit => n("playlist", Some("Drop Clip(s)")),
        Start => n("last reset", Option::None),
    }
}

// The name an undo step shows in layout `style`: FL's lowercase in a menu, capitalised in a list;
// Live's as it is. Empty in the Simple layout and for Action::None. `arg` replaces {0}.
pub fn in_layout(action: Action, arg: &str, style: Style, list: bool) -> String {
    if style == Style::Simple || action == Action::None {
        return String::new();
    }
    let names = names(action);
    let Some(name) = (if style == Style::ClipLaunch { names.live } else { Some(names.fl) }) else {
        return String::new();
    };
    let mut text = name.replace("{0}", arg);
    // FL's History row: the whole name in lower case, its first letter capitalised
    if list && style == Style::Pattern && !text.is_empty() {
        text = text.to_lowercase();
        let mut chars = text.chars();
        if let Some(first) = chars.next() {
            text = first.to_uppercase().collect::<String>() + chars.as_str();
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_per_layout() {
        assert_eq!(in_layout(Action::ClipMove, "", Style::Pattern, false), "playlist move clip");
        assert_eq!(in_layout(Action::ClipMove, "", Style::Pattern, true), "Playlist move clip");
        assert_eq!(in_layout(Action::ClipMove, "", Style::ClipLaunch, false), "Drop Clip(s)");
        assert_eq!(in_layout(Action::ClipMove, "", Style::Simple, false), "");
        assert_eq!(in_layout(Action::None, "", Style::Pattern, false), "");
        assert_eq!(in_layout(Action::InsertVolume, "KICK", Style::Pattern, true), "Knob tweak (kick - volume)");
        assert_eq!(in_layout(Action::InsertVolume, "KICK", Style::Pattern, false), "knob tweak (KICK - Volume)");
        assert_eq!(in_layout(Action::Start, "", Style::ClipLaunch, false), "");
        assert_eq!(names(Action::Start).live, None);
        assert_eq!(names(Action::Edit).fl, "edit");
    }
}
