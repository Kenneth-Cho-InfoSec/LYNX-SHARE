//! Settings › LYNX extras: the list of LYNX's own improvements (from `src/core/LynxExtras.h`)
//! and the default rules of `src/core/ExtrasDefaults.h`. No JUCE.

use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: &'static str,
    pub section: &'static str,
    pub title: &'static str,
    pub note: &'static str,
    pub settings_key: &'static str,
}

pub const ITEMS: &[Item] = &[
    Item { id: "mixer.loudness", section: "Mixer", title: "Loudness meter beside the Master (LYNX)", note: "Short-term and integrated loudness (LUFS) and the true peak of the Master's output, with a Reset button. Also in the Mixer menu.", settings_key: "ui-options.txt:mixerLoudness" },
    Item { id: "mixer.stripInserts", section: "Mixer", title: "Insert effects on the strips (LYNX)", note: "Each Mixer strip lists its insert's effects under its header: click one to open it, its dot to bypass it, drag to reorder or onto another strip (Ctrl: a copy), right-click for the slot menu. Also in the Mixer menu.", settings_key: "ui-options.txt:mixerStripInserts" },
    Item { id: "mixer.usedOnly", section: "Mixer", title: "Show only used inserts", note: "Hides the inserts nothing uses. The Master, the selected insert and any insert that receives audio always stay. Also in the Mixer menu.", settings_key: "ui-options.txt:mixerUsedOnly" },
    Item { id: "mixer.keepLostLinks", section: "Mixer", title: "Keep links to deleted inserts, greyed (LYNX)", note: "Deleting an insert keeps the links that went into it, greyed, so they can be connected again. Also in the Mixer menu.", settings_key: "ui-options.txt:mixerKeepLostLinks" },
    Item { id: "mixer.followPlaylist", section: "Mixer", title: "Mixer groups follow the Playlist (LYNX)", note: "The mixer's groups mirror the Playlist's track groups after every change. Also in the Mixer menu.", settings_key: "ui-options.txt:mixerFollowPlaylist" },
    Item { id: "mixer.peakValues", section: "Mixer", title: "Peak values under meters (LYNX)", note: "Each Mixer strip shows its highest peak since a reset, in dBFS, in a box under its meter: a click resets it, Alt+click resets every one. The meters get a little shorter. FL Studio has no such box: switch this off for FL's look. Also in the Mixer menu › View.", settings_key: "ui-options.txt:mixerPeakValues" },
    Item { id: "mixer.correlation", section: "Mixer", title: "Correlation bars (LYNX)", note: "A thin bar under each Mixer strip's meter shows the stereo correlation of its output, from −1 to +1 (green to the right, red to the left), measured only while the bars show. FL Studio has no such bar: switch this off for FL's look. Also in the Mixer menu › View.", settings_key: "ui-options.txt:mixerCorrelation" },
    Item { id: "playlist.automationLanes", section: "Playlist", title: "Automation lanes", note: "Automation can sit in lanes under a Playlist track; automation clips keep working as before. Also in the Playlist menu.", settings_key: "ui-options.txt:automationLanes" },
    Item { id: "playlist.wheelZones", section: "Playlist", title: "Wheel: scroll over the track headers, zoom over the arrangement", note: "The plain mouse wheel scrolls the tracks over the track headers and zooms the time line over the clips; Ctrl+wheel does the other one. Also in the Playlist menu, and in the Clip-launch layout's arrangement.", settings_key: "ui-options.txt:wheelZones" },
    Item { id: "playlist.midiDrop", section: "Playlist", title: "MIDI files dropped on the Playlist become pattern clips", note: "A .mid file from the Browser, the file manager or a plugin dropped on a track becomes a new pattern there: on an instrument track its notes go to the track's channel, elsewhere each MIDI track gets a new channel. The Clip-launch layout always takes them. Also in the Playlist menu.", settings_key: "ui-options.txt:midiDrop" },
    Item { id: "project.linkTracks", section: "Playlist", title: "Link Playlist tracks to mixer tracks in new projects", note: "New projects start with every Playlist track that holds clips linked to a mixer track (Track N to insert N when that leaves the sound unchanged); linked track headers show mute, solo, volume and pan. Also on the Settings › Project page, with the switch for the open project.", settings_key: "ui-options.txt:newLinkTracks" },
    Item { id: "playlist.trackInserts", section: "Playlist", title: "Show insert effects on linked tracks", note: "While Playlist tracks are linked to mixer tracks, each linked track header lists its mixer track's effects: click one to open it, its dot to bypass it, drag to reorder or onto another track. Also in Playlist › Edit.", settings_key: "ui-options.txt:trackInserts" },
    Item { id: "playlist.headerWidth", section: "Playlist", title: "Drag the track header column's right edge to widen it", note: "FL keeps the track header column at a fixed width. With this on, drag the column's right edge to make the headers wider (a double click there goes back to FL's width); the width is kept for every project. Also in the Playlist menu.", settings_key: "ui-options.txt:headerWidthDrag" },
    Item { id: "playlist.pointerClick", section: "Playlist", title: "Pointer click switch in the Playlist toolbar", note: "A switch beside Stretch: while it is lit, a click on an empty spot with the Pencil or the Brush deselects and moves the song position there, a drag draws a selection box (as FL's Select tool), and a double click places the clip. Also in the Playlist menu.", settings_key: "ui-options.txt:pointerClickButton" },
    Item { id: "playlist.clipLanes", section: "Playlist", title: "Automation clips as lanes under their tracks", note: "A track that holds only automation clips of one instrument (or of a linked mixer track) is drawn right under that instrument's track, as a lane that folds with the track's arrow; the clips stay clips on their own tracks. On by default in the Clip-launch layout, as Live's lanes. Also in the Playlist menu.", settings_key: "ui-options.txt:clipLanesPattern" },
    Item { id: "project.clipLaunchStrips", section: "Playlist", title: "New Clip-launch projects: a mixer track for every track", note: "A new project made in the Clip-launch layout links Track N to mixer track N, so every column of the Session mixer shows its strip, as a new Live set does. Only empty new projects; nothing is routed differently. Also in the Mixer menu › New projects.", settings_key: "ui-options.txt:newClipLaunchStrips" },
    Item { id: "layout.trackOnly", section: "Playlist", title: "Track-only mode (1 track = 1 instrument, the Channel rack hidden)", note: "In the Pattern layout every instrument you add gets its own instrument track, whose pencil places that instrument's own pattern. The Channel rack is hidden when the mode comes on; F6 still opens it, listing the same instruments, each playing through its track's mixer track. Also in View › Layout style.", settings_key: "ui-options.txt:trackOnly" },
    Item { id: "playlist.alwaysPianoRoll", section: "Playlist", title: "Pattern clips always open the Piano Roll", note: "Double-clicking a pattern clip or a Picker pattern always opens the Piano roll, empty or not, instead of following \"Edit patterns in\" (General page), whose Automatic opens the Channel rack for a pattern without notes, as FL Studio does. Alt+double-click on a clip still opens the Channel rack. Its only switch is here.", settings_key: "ui-options.txt:alwaysPianoRoll" },
    Item { id: "pianoRoll.songBarsRuler", section: "Piano Roll", title: "Ruler: song bars (LYNX)", note: "The Piano roll's ruler shows the bar numbers of the place in the song where the pattern plays. Also in the Piano roll's View menu.", settings_key: "ui-options.txt:prSongBars" },
    Item { id: "pianoRoll.shiftSelectsInDraw", section: "Piano Roll", title: "Shift selects with the Draw tool too, and only adds (LYNX)", note: "In the Piano roll, Shift is a selection key with the Draw tool as with the Select tool (Shift+drag draws a selection box, Shift+click selects a note), and Shift+click or a Shift box only adds notes to the selection; Ctrl+Shift+click still takes a note out. Off, as in FL Studio: Shift with the Draw tool adds a note in stretch mode or drags a copy, and Shift with the Select tool adds a note or takes it out. Also in the Piano roll's View menu.", settings_key: "ui-options.txt:prShiftSelectInDraw" },
    Item { id: "pianoRoll.stackedLanes", section: "Piano Roll", title: "Stacked controller lanes (LYNX)", note: "A \"+\" beside the event lane's chooser adds lanes above it (up to five in all: velocity, pan, mod X, any pattern event lane...), each with its own chooser and \"×\"; drag the line between two lanes to share their height. Always offered in the Clip-launch layout. Also in the Piano roll's View menu.", settings_key: "ui-options.txt:prStackedLanesExtra" },
    Item { id: "editing.tempTools", section: "Editing", title: "Hold a tool key for a temporary tool", note: "In the Playlist and the Piano roll, holding a tool's key (C for the Knife, D for the Eraser...) uses that tool until the key is let go; a quick tap still picks the tool. Also in the Playlist menu.", settings_key: "ui-options.txt:tempTools" },
    Item { id: "general.hoverValues", section: "Editing", title: "Show a control's value next to the mouse when hovering over it (LYNX)", note: "The value of the knob or fader under the mouse shows beside the cursor, not only in the hint bar. Also on the General page.", settings_key: "ui-options.txt:hoverValues" },
    Item { id: "general.stretchedClipsLoop", section: "Editing", title: "Stretched pattern clips loop their pattern (LYNX)", note: "A pattern clip made longer than its pattern plays the pattern again until the clip ends; FL Studio plays it once and is silent after it. On by default. Also on the General page.", settings_key: "ui-options.txt:stretchedClipsLoop" },
    Item { id: "polyEdit.prepareOnOpen", section: "Editing", title: "Prepare edited clips when a project opens (LYNX)", note: "When a project opens, the audio clips whose notes were edited in Edit notes (polyphonic) are prepared in the background, so the editor opens ready to play a dragged note. Also in that editor's Options menu.", settings_key: "ui-options.txt:polyPrepareOnOpen" },
    Item { id: "transport.wToStart", section: "Transport", title: "W moves the playback marker to the start (as Home)", note: "The REAPER key for going back to the start of the song or pattern, beside FL's Home; the typing keyboard keeps W while it is on. Also in the Stop button's right-click menu.", settings_key: "ui-options.txt:wToStart" },
    Item { id: "simple.loopDetect", section: "Simple workflow", title: "Dropped loops take the tempo and key found in their audio", note: "In the Simple layout a loop whose file and name don't say its tempo or key is analysed when it is dropped: a loop of whole beats keeps the project's tempo and a key it finds follows the project key, as BandLab's loops do. On by default. Also in the Browser options menu of the Simple layout.", settings_key: "ui-options.txt:simpleLoopDetect" },
    Item { id: "simple.projectName", section: "Simple workflow", title: "Project name at the top (BandLab)", note: "In the Simple layout the project's name shows centred at the top of the window, over the transport, as BandLab shows it. Also in the View menu of the Simple layout.", settings_key: "ui-options.txt:simpleProjectName" },
    Item { id: "simple.dropStrip", section: "Simple workflow", title: "Show the drop strip under the tracks when the project has tracks", note: "The Simple layout shows the \"Drop a loop, audio or MIDI file here\" strip under the tracks only while the project is empty; on, it stays under the tracks. Files can be dropped under the tracks either way, and the round + under the tracks and + Add track in the title bar add a track. Also in the Playlist menu of the Simple layout.", settings_key: "ui-options.txt:simpleDropStrip" },
    Item { id: "simple.touchMode", section: "Simple workflow", title: "Touch mode", note: "For a touch screen: in the Simple layout the controls are finger-sized, two fingers scroll the timeline and the editor and a pinch zooms them, and a long press on a knob opens a value pop-up with - and +. In every layout a long press opens the menu of what is under the finger. A mouse works as before. Suggested once when a finger is first used. Also in the View menu of the Simple layout.", settings_key: "ui-options.txt:touchMode" },
    Item { id: "record.lastLoopPassPlays", section: "Recording", title: "After loop recording, only the last pass plays", note: "The earlier passes stay under it, muted, to pick from. Also in the recording options menu.", settings_key: "ui-options.txt:recordLastPassPlays" },
    Item { id: "detail.windowKey", section: "Device view", title: "W shows or hides the selected device's window", note: "A key for the selected device's own window. Also in the Device view's options menu.", settings_key: "ui-options.txt:detailExtraWindowKey" },
    Item { id: "detail.selectInMixer", section: "Device view", title: "Selecting a device selects its insert in the Mixer", note: "The Mixer follows the device picked in the Device view. Also in the Device view's options menu.", settings_key: "ui-options.txt:detailExtraSelectInMixer" },
    Item { id: "general.escCloses", section: "Windows", title: "Esc closes the focused window", note: "As in FL Studio, on by default: Esc closes the focused Playlist, Channel rack, Piano roll or Mixer (Pattern layout) and plugin and tool windows. While the Playlist or the Piano roll has a selection, the first Esc clears it. Off: Esc leaves the windows open. Also on the General page.", settings_key: "ui-options.txt:escClosesWindows" },
    Item { id: "general.escClearsSelection", section: "Windows", title: "Esc clears the selection first", note: "On by default: while the Playlist or the Piano roll has a selection, the first Esc clears it and the next one closes the window. Off, as in FL Studio: Esc closes the window at once and the selection stays. Its only switch is here.", settings_key: "ui-options.txt:escClearsSelection" },
    Item { id: "playlist.rulerSeeksAnyTool", section: "Playlist", title: "A click on the ruler moves the song position with every tool", note: "In FL Studio a click on the Playlist's or Piano roll's ruler with the Select or Zoom tool selects or zooms a time range and leaves the song position. On: those tools move the song position too, like the others; Ctrl+drag, a double-click drag or a right drag still select a range. Off by default. Also in the Playlist ruler's right-click menu.", settings_key: "ui-options.txt:rulerSeeksAnyTool" },
    Item { id: "playlist.sectionsLane", section: "Playlist", title: "Sections lane", note: "A lane under the Playlist's ruler with named song sections (Intro, Verse, Chorus...): drag one to move it with every clip, automation and marker under it, Ctrl+drag to copy it, drop it onto another to swap them. FL Studio has only time markers; an .flp export writes a marker at each section's start. Also in the Playlist menu › View.", settings_key: "ui-options.txt:sectionsLane" },
    Item { id: "playlist.chordLane", section: "Playlist", title: "Chord lane", note: "A lane under the Playlist's ruler with the song's chords: draw them, pick them from the key's degree chords or detect them from the notes or an audio clip; channels can follow them while the song plays, and the Chord pad can play them. FL Studio has no chord track; an .flp export writes a marker at each chord's start. Also in the Playlist menu › View.", settings_key: "ui-options.txt:chordLane" },
    Item { id: "pianoRoll.chordHighlight", section: "Piano Roll", title: "Highlight the Chord lane's chord (LYNX)", note: "The Piano roll's rows light the notes of the Chord lane's chord at the song position instead of the scale, and switch as the song plays. Also in the Piano roll's View menu.", settings_key: "ui-options.txt:prChordHighlight" },
    Item { id: "playlist.shadeFadedAudio", section: "Playlist", title: "Shade faded audio (LYNX)", note: "The Pattern layout also darkens the part of an audio clip that a fade takes away, as the Clip-launch layout and Live do; FL Studio draws only the fade curve. Also in Playlist › View.", settings_key: "ui-options.txt:shadeFadedAudio" },
    Item { id: "playlist.dimUnselectedTracks", section: "Playlist", title: "Dim unselected tracks (LYNX)", note: "In the Pattern layout, while Playlist tracks are selected, the other tracks' rows step back under a light dark veil, so the selection is where the eye goes. FL Studio doesn't dim them: switch this off for FL's look. Also in Playlist › View.", settings_key: "ui-options.txt:dimUnselectedTracks" },
    Item { id: "playlist.darkenMutedTracks", section: "Playlist", title: "Darken switched-off tracks (LYNX)", note: "In the Pattern layout, a Playlist track switched off (its LED dark) also steps back as a whole row: its lane and clips go under a dark veil. FL Studio greys only the track's clips and header: switch this off for FL's look. Also in Playlist › View.", settings_key: "ui-options.txt:darkenMutedTracks" },
    Item { id: "playlist.routingHints", section: "Playlist", title: "Routing hints (LYNX)", note: "A Playlist track holds clips only: each clip plays through its channels' mixer inserts. Pointing at a track header that has no instrument or audio link says where its clips are heard, for example \"plays Kick → insert 1\". FL Studio shows only the track's name: switch this off for FL's hint. Its only switch is here.", settings_key: "ui-options.txt:routingHints" },
    Item { id: "playlist.clipLanesFolded", section: "Playlist", title: "Automation lanes start folded when a project opens (Clip-launch layout)", note: "As in Live, a project opened or imported shows its tracks' automation lanes folded the first time the Clip-launch arrangement shows it; each track's lane arrow unfolds them. Also in the Playlist menu of the Clip-launch layout.", settings_key: "ui-options.txt:clipLanesFoldedLive" },
    Item { id: "controlBar.liveScale", section: "Clip-launch workflow", title: "Live's scale control: switch, root and mode (LYNX)", note: "The Clip-launch control bar shows Live's three scale controls instead of the one key box: the scale switch turns the project key on or off, the root and the mode choose it, and both stay dimmed while the switch is off. A right-click still opens the Key menu. Also in the Key menu of the Clip-launch layout.", settings_key: "ui-options.txt:liveScaleControl" },
    Item { id: "playlist.trackStates", section: "Playlist", title: "Hide and deactivate tracks", note: "The Playlist track menu gets Hide track, the Playlist menu Show hidden tracks and Hide unused tracks, and the Channel rack and Mixer menus Deactivate: a deactivated channel or insert unloads its plugins and is silent, its settings kept. Also always on in the Clip-launch and Simple layouts.", settings_key: "ui-options.txt:trackStates" },
    Item { id: "playlist.trackVersions", section: "Playlist", title: "Track versions in the Playlist track menu", note: "The Playlist track menu gets Track versions: named alternate versions of a track's clips, automation lanes and own insert's effects, switched from the menu or the version tag on the header; Promote copies the time selection of another version into the one that plays. Also always on in the Clip-launch layout, and for a track that has versions.", settings_key: "ui-options.txt:trackVersions" },
    Item { id: "editing.muteKeyToggles", section: "Editing", title: "Alt+M toggles: pressed again, it unmutes (LYNX)", note: "In FL Studio Alt+M only mutes the selected clips or notes and Shift+Alt+M unmutes them. On: Alt+M on clips or notes that are all muted already unmutes them, in the Playlist and the Piano roll; Shift+Alt+M still unmutes. Also in the Playlist's Edit menu.", settings_key: "ui-options.txt:muteKeyToggles" },
    Item { id: "editing.plainArrowsMove", section: "Editing", title: "Arrow keys move the selection without Shift (LYNX)", note: "In FL Studio the arrow keys alone scroll the Piano roll and the Playlist, and Shift+arrows move the selected notes or clips (Ctrl+Up / Down: an octave). On: the arrows alone move the selection too, in the Pattern layout as in the Clip-launch and Simple layouts. Its only switch is here.", settings_key: "ui-options.txt:plainArrowsMove" },
    Item { id: "general.startPage", section: "Windows", title: "Show the start page when LYNX starts (recent projects and templates)", note: "At start-up a page lists the recent projects (with a search box) and the templates over the start-up project, which stays open behind it (Esc keeps it). Not on the first start, which shows the welcome card, nor when a project is opened from a file. Also in File › Start page...", settings_key: "ui-options.txt:startPage" },
    Item { id: "playlist.rangeEdits", section: "Playlist", title: "Range edits on chosen tracks (Ctrl+Alt+drag)", note: "Ctrl+Alt+drag in the Playlist draws a time range over only the tracks (or the one automation lane) it crosses: Delete, Cut, Copy, Paste, Duplicate, Split and Render to audio then act on just that part, clips and automation lanes, and a drag inside it moves it. The other tracks stay as they are. Also always on in the Clip-launch layout's Arrangement.", settings_key: "ui-options.txt:rangeEdits" },
    Item { id: "file.alwaysCollect", section: "Files", title: "Always collect and save", note: "Every save first copies the files the project uses from outside its folder into its Samples/Imported folder and makes the project use the copies (File › Collect all and save), so the project's folder always opens complete, here or on another computer. It takes more disk space. Also in the File menu, under Collect all and save.", settings_key: "ui-options.txt:alwaysCollect" },
    Item { id: "export.noDialog", section: "Files", title: "Export to the File name's folder without asking", note: "The Export window's Export... writes straight to the name its File name field gives, wildcards and folders included, inside the folder you last exported to (or the project's folder), without the file dialog. A file that exists already is still confirmed. The line under File name shows the whole path. Also in the Export window's Wildcards menu.", settings_key: "ui-options.txt:exportNoDialog" },
    Item { id: "file.saveWindowAlways", section: "Files", title: "Save as and Save to new project folder use the Save as window (LYNX)", note: "File › Save as... and File › Save to new project folder... open the Save as window (name, location, a project folder, the used samples copied into it) also for a project that is saved already, instead of the file dialog. Off, as in FL Studio: that window opens only for the first save of a new project, and its Skip button gives the file dialog. Its only switch is here.", settings_key: "ui-options.txt:saveWindowAlways" },
    Item { id: "editing.zoomAtSongPosition", section: "Editing", title: "Zoom around the song position", note: "The wheel and the zoom keys of the Playlist and the Piano roll keep the song position (the playhead) where it is on screen while it is in view, so an exact edit point stays under the eye. Off, as in FL Studio: the wheel zooms around the mouse pointer. Also in the Playlist ruler's right-click menu › Zoom.", settings_key: "ui-options.txt:zoomAtSongPosition" },
    Item { id: "editing.zoomKeysLynx", section: "Editing", title: "Zoom keys: LYNX's anchor, and Shift+5 again goes back (LYNX)", note: "PgUp and PgDn zoom the Playlist and the Piano roll around the playhead while it plays on screen, else around the selected clips or notes, else around the view's centre, and the zoom-to-selection key (Shift+5) pressed again goes back to the view before. Off, as in FL Studio: the keys zoom around the mouse pointer (or keep the view's left edge when the pointer is elsewhere) and Shift+5 pressed again changes nothing. Always on in the Clip-launch and Simple layouts. Also in the Playlist ruler's right-click menu › Zoom.", settings_key: "ui-options.txt:zoomKeysLynx" },
    Item { id: "playlist.gainHandleFollowsView", section: "Playlist", title: "The clip gain handle stays in view", note: "An audio clip's gain handle (the half circle on its bottom edge) moves to the middle of the part of the clip that shows when the clip's own middle is scrolled out of view, so it can be reached at any zoom. Off, as in FL Studio: it stays in the clip's middle. Also in the gain handle's right-click menu.", settings_key: "ui-options.txt:gainHandleFollowsView" },
    Item { id: "export.doneSound", section: "Export", title: "Play a sound when an export finishes", note: "A short chime plays when Export audio, stems or sections are written, so a long render can run while you do something else. FL Studio plays nothing. Also in File › Export.", settings_key: "ui-options.txt:exportDoneSound" },
    Item { id: "export.doneWindow", section: "Export", title: "Show a window when an export finishes", note: "A window names the file(s) written, with the peak level, and a button that shows them in their folder. Off, as in FL Studio: the hint bar says it for a few seconds. Also in File › Export.", settings_key: "ui-options.txt:exportDoneWindow" },
    Item { id: "audioEditor.wheelScrolls", section: "Audio editor", title: "Wheel scrolls (LYNX)", note: "In the audio editor the mouse wheel scrolls and Ctrl+wheel zooms, as in LYNX's earlier versions. Off, as in FL Studio's Edison: the wheel zooms around the mouse and Shift+wheel scrolls. Also in the audio editor's View menu.", settings_key: "ui-options.txt:audioEditorWheelScrolls" },
    Item { id: "toolbar.grouped", section: "Toolbar", title: "Grouped look (framed panels, steady spacing)", note: "The main toolbar draws each panel in a raised frame and keeps the panels in their places when the window is resized (the spare room goes into one gap). Off, as in FL Studio: sunk panels spread over the width. Pattern layout. Also in the toolbar's right-click menu.", settings_key: "ui-options.txt:toolbarGrouped" },
    Item { id: "theme.softLook", section: "Appearance", title: "Soft look (flat, muted colors, slimmer rows)", note: "Flat steps and buttons, muted track, pattern and channel colors, slimmer Channel rack rows and plugin header, close to how LYNX 0.1.29 looked. The FL-like look stays the default. Also in Options › Theme › Appearance.", settings_key: "theme.lynxtheme:look" },
    Item { id: "theme.tracksFromAccent", section: "Appearance", title: "Tracks take a muted shade of the accent color", note: "Tracks, mixer tracks and channels without a color of their own take a muted shade of the accent. Off, or with LYNX's own red accent: FL's grey. The Tracks dot overrides it. Also in Options › Theme.", settings_key: "theme.lynxtheme:tracksFromAccent" },
    Item { id: "plugins.recent", section: "Plugins", title: "Recent plugins in the plugin lists", note: "The last 8 plugins you picked, at the top of the Quick-add palette, the Plugin picker, the empty mixer slot's menu and the Channel rack's + menu. FL Studio has no Recent list. Its only switch is here.", settings_key: "ui-options.txt:pluginRecent" },
    Item { id: "plugins.oneRow", section: "Plugins", title: "One row per plugin installed in several formats", note: "A plugin installed as VST3, CLAP and VST is one row: a new pick loads VST3, else CLAP, else VST, and a right-click picks another. Off, as in FL Studio: one row per build. Projects keep the format they hold. Its only switch is here.", settings_key: "ui-options.txt:pluginOneRow" },
    Item { id: "browser.midiPreview", section: "Browser", title: "MIDI files play when clicked in the Browser", note: "A .mid file clicked in the Browser (or Space / Play) plays its notes on the selected channel at the project's tempo, up to 30 s. Off, as in FL Studio: nothing plays. Its only switch is here.", settings_key: "ui-options.txt:browserMidiPreview" },
    Item { id: "browser.tabCompletes", section: "Browser", title: "Tab completes the Browser's search", note: "While you type in the Browser's search, the rest of a tag (#word) or a folder name shows greyed after the text, and Tab takes it. Off: nothing is completed. Its only switch is here.", settings_key: "ui-options.txt:browserTabCompletes" },
    Item { id: "browser.doubleClickAdds", section: "Browser", title: "Double-click a sample in the Browser to add it to a new channel (LYNX)", note: "A double click on an audio file in the Browser makes a new Sampler channel with it. Off, as in FL Studio: a double click only previews the sample, Enter loads it into the selected channel and the right-click menu's \"Open in a new channel\" adds it. Always on in the Clip-launch layout, as in Live. Its only switch is here.", settings_key: "ui-options.txt:browserDoubleClickAdds" },
    Item { id: "browser.recentDownloads", section: "Browser", title: "Recent downloads in the Browser (LYNX)", note: "The Browser lists the audio files that arrive in your Downloads folder, newest first, each with an Analyse button (tempo, key, loudness, Use in project), and a notice offers to analyse a new one. LYNX watches the folder only once you open the entry, on the system's change notifications. Off: no entry and no notice. Its only switch is here.", settings_key: "ui-options.txt:browserRecentDownloads" },
    Item { id: "playlist.pinnedTracks", section: "Playlist", title: "Pin tracks to the top of the Playlist (LYNX)", note: "The Playlist track menu gets Pin to top: a pinned track stays in a band under the ruler while the other tracks scroll under it, as in REAPER (a pinned group header takes its group along). The pins are saved with the project. Off: the menu item goes and every track scrolls, as in FL Studio; the pins stay in the project. Its only switch is here.", settings_key: "ui-options.txt:pinnedTracks" },
    Item { id: "playlist.mixerRows", section: "Playlist", title: "Master and return rows at the bottom of the Playlist (LYNX)", note: "A section under the Playlist's tracks shows the return inserts (the ones other inserts send to) and the Master, as Live and Bitwig keep them at the bottom of the arrangement: a level meter with the dB scale and the peak, mute, solo and the volume of each, without opening the Mixer. Its right-click menu picks the rows. Also in the Playlist menu › View.", settings_key: "ui-options.txt:playlistMixerRows" },
    Item { id: "playlist.routingCables", section: "Playlist", title: "Routing cables beside the Playlist tracks (LYNX)", note: "A narrow column left of the Playlist's track headers draws the selected track's routing as cables: its route to the Master, its sends and sidechains to other inserts (red), and what comes into it (blue). Each cable ends at the row that shows that insert (a linked track, a Master or return row) or at a numbered tag. Point at a cable to read it, double-click it to open the Mixer there. FL Studio shows routing cables only in the Mixer. Also in the Playlist menu › View.", settings_key: "ui-options.txt:routingCables" },
    Item { id: "playlist.timeSelectionDrag", section: "Playlist", title: "Drag a time selection on the ruler: move it, or resize it at its edges (LYNX)", note: "On the Playlist's ruler a plain drag inside the time selection moves it, and its left and right edges are handles that make it longer or shorter. Off, as in FL Studio: a plain press on the ruler sets the song position; Shift+drag moves the selection and a right-drag moves its nearer edge. Always on in the Clip-launch and Simple layouts. Its only switch is here.", settings_key: "ui-options.txt:timeSelectionDrag" },
    Item { id: "playlist.wideMeters", section: "Playlist", title: "Wide track meters with the dB scale (LYNX)", note: "The level meters at the right of the Playlist's track headers get wider, with the dB scale on tall rows and the highest peak since a reset above the bars (a click on it resets it, Alt+click every one). The header column gets a little wider, so the track names keep their room. Off, as in FL Studio: a thin stereo bar. Also in the Playlist menu › View › Track headers.", settings_key: "ui-options.txt:playlistWideMeters" },
    Item { id: "toolbar.meterValues", section: "Toolbar", title: "Peak values on the output meter (LYNX)", note: "The toolbar's output meter shows the highest peak of each side since a reset as a number in dBFS beside its bars, red from 0 dB; a click on the numbers resets them. FL Studio shows the level only in the hint bar while the mouse is over the meter. Also in the output meter's right-click menu.", settings_key: "ui-options.txt:toolbarMeterValues" },
    Item { id: "toolbar.secondaryTime", section: "Toolbar", title: "A second time readout beside the song position (LYNX)", note: "Beside the toolbar's time display a smaller readout shows the song position in another unit at the same time (bars when the main one shows time, time when it shows bars, or SMPTE), as REAPER's secondary time unit and Logic's display do. The main display stays as it is; when the toolbar has no room for it, it is in the » menu at the toolbar's right end. Also in the time display's right-click menu › Secondary time unit (LYNX).", settings_key: "ui-options.txt:secondaryTime" },
    Item { id: "playlist.markerNumberKeys", section: "Playlist", title: "Number keys 1-9 jump to time markers (REAPER)", note: "With the Playlist focused and the typing keyboard off, 1 to 9 move the song position to the first to ninth time marker, as in REAPER. Off, as in FL Studio, where those keys zoom (1-5) and pitch or reverse the selected clips (7-9). \"Jump to time marker 1...9\" can also get keys of their own in Manage shortcuts. Its only switch is here.", settings_key: "ui-options.txt:markerNumberKeys" },
    Item { id: "general.emptyDoubleClick", section: "Windows", title: "Double-click the empty workspace to show the Playlist (LYNX)", note: "A double click on the empty space behind the windows brings the Playlist back, and the card there says so. FL Studio does nothing there. Its only switch is here.", settings_key: "ui-options.txt:emptyDoubleClick" },
    Item { id: "markers.commands", section: "Playlist", title: "Command markers: a marker named !stop, !pause, !goto 9 or !metronome runs it (LYNX)", note: "When Song playback reaches a marker whose name starts with \"!\", it runs that command: !stop stops (and goes back as Stop does), !pause pauses there, !goto 9 jumps to bar 9 (or !goto Chorus to the marker named Chorus), !metronome on / off / alone switches the click. REAPER's numbers !1016, !1008 and !40364 work too. The export plays straight through, as with FL's marker actions. Its only switch is here.", settings_key: "ui-options.txt:commandMarkers" },
    Item { id: "markers.range", section: "Playlist", title: "Markers named =START and =END set the song's export range (LYNX)", note: "An export of the whole song starts at a marker named =START and ends at one named =END (either alone works), as in REAPER, so the range needs no selection and does not follow the song's length. Its only switch is here.", settings_key: "ui-options.txt:rangeMarkers" },
    Item { id: "editing.selectToolResizes", section: "Editing", title: "The Select tool resizes clips and notes from their edges (LYNX)", note: "With the Select tool, dragging the edge of a clip in the Playlist or of a note in the Piano roll resizes it, as the Pencil does; a press anywhere else still selects. Off, as in FL Studio: the Select tool only selects. Its only switch is here.", settings_key: "ui-options.txt:selectToolResizes" },
    Item { id: "mixer.altClickDeletes", section: "Mixer", title: "Alt+click on an effect slot deletes it (LYNX)", note: "Alt+click on a filled insert slot, in the Mixer or in a linked Playlist track's effects list, deletes its effect after FL's confirmation (unless you ticked \"Remember my choice\"). Off, as in FL Studio: Alt+click opens the effect like a click. Its only switch is here.", settings_key: "ui-options.txt:slotAltClickDeletes" },
    Item { id: "mixer.slotDragCopy", section: "Mixer", title: "Drag an effect slot onto another insert to copy it (LYNX)", note: "Drag a slot's name from the Mixer's effect slots onto another mixer track: a copy of the effect with its exact settings (its mix and on / off too) goes into that track's first free slot, or into the slot you drop it on. FL Studio copies an effect by dragging \"Save preset as...\" from the slot's menu, which works here as well. Its only switch is here.", settings_key: "ui-options.txt:slotDragCopy" },
    Item { id: "toolbar.pinnedActions", section: "Toolbar", title: "Pinned actions from the command palette (LYNX)", note: "Right-click a row of the command palette › Pin to toolbar: the action gets a button in a row under the toolbar (shown only once something is pinned), or in the Pinned actions panel when you show that panel. Toolbar presets keep them. FL Studio has no command palette. Also in Customize › Pinned actions.", settings_key: "ui-options.txt:pinnedActions" },
    Item { id: "toolbar.workTime", section: "Toolbar", title: "Working time panel (LYNX)", note: "A toolbar panel shows how long the project has been open, summed over its saves (the working time of Project info), and the time since the last save. FL Studio shows it only in Project info. Also in the toolbar's right-click menu › Panels.", settings_key: "ui-options.txt:toolbarGroups" },
    Item { id: "toolbar.keyboardMiddleClick", section: "Toolbar", title: "Middle-click the typing keyboard button to open the instrument it plays (LYNX)", note: "A middle click on the toolbar's typing keyboard button opens the window of the instrument the typing keyboard plays (the selected channel), or the Channel rack when there is none. FL Studio does nothing on that click. Its only switch is here.", settings_key: "ui-options.txt:keyboardMiddleClick" },
    Item { id: "playlist.headerRoom", section: "Playlist", title: "Wide linked track headers show an I/O column (LYNX)", note: "When the track header column is made wider, a linked track's volume fader stops at 150 px and the room shows the track's input, output and sends instead, as REAPER's track panel does. Off: the fader gets as long as the header. Also in Customize › Track header, with the choice of what the linked headers show.", settings_key: "ui-options.txt:headerRoom" },
    Item { id: "clipFades.imported", section: "Playlist", title: "Imported and dropped audio clips get a fade in and out (LYNX)", note: "A new audio clip made from a file (dropped on the Playlist or a track header, or added from the Browser) starts with the default fade at both ends. FL Studio's new clips have no fade. Also in Settings › Project › Clip fades and crossfades, with the length and shape.", settings_key: "ui-options.txt:clipFades (imported)" },
    Item { id: "clipFades.recorded", section: "Playlist", title: "Recorded audio clips get a fade in and out (LYNX)", note: "Every take placed in the Playlist after a recording starts with the default fade at both ends, as REAPER's recorded items do. FL Studio's takes have no fade. Also in Settings › Project › Clip fades and crossfades, with the length and shape.", settings_key: "ui-options.txt:clipFades (recorded)" },
    Item { id: "clipFades.split", section: "Playlist", title: "A cut gives both pieces a fade at the cut (LYNX)", note: "The Knife, Split here, Ctrl+E, a split at the song position, Chop and a time selection's Split give each piece the default fade where it was cut, so the pieces stay click-free after you move them apart. Off: the pieces join seamlessly, as in FL Studio. Also in Settings › Project › Clip fades and crossfades, with a crossfade at the cut.", settings_key: "ui-options.txt:clipFades (split)" },
    Item { id: "playlist.sliceEscape", section: "Playlist", title: "Escape cancels a slice in progress (LYNX)", note: "While the Slice tool is held down in the Playlist, Escape drops the cut and nothing changes. FL Studio cuts when you let go, whatever you press. Its only switch is here.", settings_key: "ui-options.txt:sliceEscape" },
    Item { id: "playlist.sliceHoverLine", section: "Playlist", title: "The Slice tool shows its line before you click (LYNX)", note: "With the Slice tool, a faint line follows the mouse over the clips and shows where a click would cut, snapped to the grid as the cut will be. FL Studio shows its line only while the button is held. Its only switch is here.", settings_key: "ui-options.txt:sliceHoverLine" },
    Item { id: "playlist.fileMarkerHints", section: "Playlist", title: "Name a file's markers in the hint bar (LYNX)", note: "Pointing at a marker or region flag of a WAV on an audio clip shows its name and time in the hint bar. FL Studio draws the flags without names. Its only switch is here.", settings_key: "ui-options.txt:fileMarkerHints" },
    Item { id: "playlist.stretchSpeeds", section: "Playlist", title: "Show stretch speeds on clips (LYNX)", note: "While a stretch marker is pointed at or dragged, each part of the clip between two markers shows its playback speed (x1.25 faster, x0.80 slower) and a light tint. Its only switch is here.", settings_key: "ui-options.txt:stretchSpeeds" },
    Item { id: "playlist.stretchGrip", section: "Playlist", title: "Stretch grip under audio clip titles (Pattern layout, LYNX)", note: "With the Playlist's STRETCH switch on, the band under an audio clip's title stretches the clip from its start: drag a beat of it onto the grid line you want (Alt: no snap, Shift: fine), or turn the wheel over it (one grid step, Alt: a tenth). In FL Studio that band moves the clip, so this is off in the Pattern layout. Its only switch is here.", settings_key: "ui-options.txt:stretchGrip" },
    Item { id: "playlist.stretchGripOther", section: "Playlist", title: "Stretch grip under audio clip titles (Clip-launch and Simple layouts, LYNX)", note: "The same stretch grip in the Clip-launch and Simple layouts, where no FL gesture uses that band. Its only switch is here.", settings_key: "ui-options.txt:stretchGripOther" },
    Item { id: "audio.autoWarpDrop", section: "Playlist", title: "Audio dropped on the Playlist follows the tempo (Pattern layout, LYNX)", note: "A loop or a long recording dropped on the Playlist gets warp markers at once (its tempo from its name, else from its audio), so it plays in time and follows the project's tempo, as in Ableton Live. Short one-shots keep their own speed. FL Studio places audio at its own speed, so this is off in the Pattern layout. Its only switch is here.", settings_key: "ui-options.txt:autoWarpDrop" },
    Item { id: "audio.autoWarpDropClipLaunch", section: "Playlist", title: "Audio dropped in the Clip-launch layout follows the tempo", note: "The same in the Clip-launch layout, on the clip grid and on the Playlist: a dropped loop or long recording is warped to the project's tempo at once, as Live does by default. Short one-shots keep their own speed. Its only switch is here.", settings_key: "ui-options.txt:autoWarpDropClipLaunch" },
    Item { id: "plugins.latencyTransport", section: "Plugins", title: "Tempo-synced effects follow the latency before them (Pattern layout, LYNX)", note: "An effect placed after effects that add latency (a linear-phase EQ, a look-ahead limiter) gets its audio that much later, but FL Studio tells it the song position of the insert's input, so an LFO or volume shaper (ShaperBox, LFOTool, Gross Beat) runs early. With this on, each effect is told the position of the audio it gets, as in REAPER and Bitwig. An FL project with such a chain then sounds different from FL Studio, so this is off in the Pattern layout. Its only switch is here.", settings_key: "ui-options.txt:latencyTransport" },
    Item { id: "plugins.latencyTransportOther", section: "Plugins", title: "Tempo-synced effects follow the latency before them (Clip-launch and Simple layouts, LYNX)", note: "The same in the Clip-launch and Simple layouts: each effect is told the song position of the audio it gets, so tempo-synced effects stay on the beat wherever they sit in a chain. Its only switch is here.", settings_key: "ui-options.txt:latencyTransportOther" },
    Item { id: "playlist.dragMovesTracks", section: "Playlist", title: "Drag a track header to move the track (LYNX)", note: "Dragging a Playlist track header up or down moves the track there (with its group; right / left puts it into or out of a group), as in most other DAWs. Off: only Alt+drag moves, and FL Studio's Shift+wheel and the track menu's Move up / down stay as they are. FL Studio does nothing on that drag. Its only switch is here.", settings_key: "ui-options.txt:trackDragMoves" },
    Item { id: "editing.pasteOsFiles", section: "Editing", title: "Ctrl+V pastes files copied in the file manager (LYNX)", note: "Audio or MIDI files copied in Explorer, Finder or another file manager are pasted with Ctrl+V as if they were dropped there: in the Playlist at the playhead on the selected track, in the Channel rack as new channels, in the Browser into the selected folder. Only when they were copied after LYNX's own last copy (or LYNX's clipboard is empty): otherwise Ctrl+V pastes LYNX's clips, steps or notes as before. FL Studio ignores such files. Its only switch is here.", settings_key: "ui-options.txt:pasteOsFiles" },
    Item { id: "rack.shiftDragSelection", section: "Channel Rack", title: "Shift+drag a selected channel's volume or pan knob: every selected channel follows (LYNX)", note: "With several channels selected in the Channel rack, Shift+drag on the volume or pan knob of one of them moves that knob on every selected channel, each by the same amount. FL Studio's Shift does nothing on these knobs. Its only switch is here.", settings_key: "ui-options.txt:rackShiftDragSelection" },
    Item { id: "rack.selectionControls", section: "Channel Rack", title: "Knobs and mute switches of a selected channel change every selected channel (LYNX)", note: "With several channels selected in the Channel rack, a plain drag or reset of one of their volume or pan knobs, and a click on one of their mute switches, act on every selected channel, as Ableton Live's mixer does. Off, as in FL Studio: only that channel changes (the channel menu's Mute selected stays). Its only switch is here.", settings_key: "ui-options.txt:rackSelectionControls" },
    Item { id: "patterns.cloneKeepsNames", section: "Playlist", title: "Keep existing pattern names when cloning", note: "On by default: Clone (Patterns menu, the Picker's pattern menu, Ctrl+Shift+C) names the copy after its source (\"Pattern 3 #2\") and leaves every other pattern's name as it is. Off, as in FL Studio: a copy of a pattern with a default name takes the next number and the default-named patterns after it move down one (Pattern 4 becomes Pattern 5). Its only switch is here.", settings_key: "ui-options.txt:cloneKeepsNames" },
    Item { id: "midi.gamepad", section: "Controllers", title: "Use a game controller", note: "A game controller plays the transport and can be linked to any control like a MIDI controller. Also on the MIDI page.", settings_key: "midi-settings.txt:gamepad" },
];

// --- the Extras page's grouping and previews (round 190qx) --------------------------------------

/// The areas the Extras page shows, in this order. The list above is in the order the extras
/// landed, so one area's items are spread over it. A section missing here goes last.
pub const SECTION_ORDER: &[&str] = &[
    "Windows", "Appearance", "Toolbar", "Editing", "Transport", "Playlist", "Channel Rack",
    "Piano Roll", "Mixer", "Audio editor", "Recording", "Export", "Files", "Browser", "Plugins",
    "Device view", "Clip-launch workflow", "Simple workflow", "Controllers",
];

/// The place of `section` in [`SECTION_ORDER`]; a section not in it sorts after every one that is.
pub fn section_rank(section: &str) -> usize {
    SECTION_ORDER
        .iter()
        .position(|s| *s == section)
        .unwrap_or(SECTION_ORDER.len())
}

/// The extras that only change what you see: the page draws a small picture beside each switch.
pub const VISUAL_IDS: &[&str] = &[
    "mixer.loudness",
    "mixer.stripInserts",
    "playlist.trackInserts",
    "playlist.sectionsLane",
    "playlist.chordLane",
    "playlist.shadeFadedAudio",
    "pianoRoll.chordHighlight",
    "simple.projectName",
    "controlBar.liveScale",
    "general.hoverValues",
    "pianoRoll.songBarsRuler",
    "mixer.peakValues",
    "mixer.correlation",
    "playlist.dimUnselectedTracks",
    "playlist.darkenMutedTracks",
    "toolbar.grouped",
    "playlist.sliceHoverLine",
    "playlist.stretchSpeeds",
];

pub fn is_visual(id: &str) -> bool {
    VISUAL_IDS.contains(&id)
}

/// The switch's caption without LYNX's own mark: a trailing " (LYNX)" goes (ExtrasPage).
pub fn without_lynx_mark(caption: &str) -> String {
    let text = caption.trim_end();
    match text.strip_suffix("(LYNX)") {
        Some(rest) => rest.trim_end().to_string(),
        None => text.to_string(),
    }
}

/// Where the Extras page's switches stand: the line beside the FL-exact / Recommended buttons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageState {
    pub on: i32,
    pub at_default: i32,
    pub fl_exact: i32,
    pub text: String,
}

/// `ExtrasPage::refresh`: counts the switches that are on, at their default and at FL-exact, and
/// says which of the three the page is.
pub fn page_state(items: &[Item], is_on: impl Fn(&str) -> bool) -> PageState {
    let mut on = 0;
    let mut at_default = 0;
    let mut fl_exact = 0;
    for item in items {
        let lit = is_on(item.id);
        on += lit as i32;
        at_default += (lit == default_on(item.id)) as i32;
        fl_exact += (lit == fl_exact_on(item.id)) as i32;
    }
    let n = items.len() as i32;
    let text = if at_default == n {
        format!("Now: Recommended ({on} of {n} on)")
    } else if fl_exact == n {
        "Now: FL-exact".to_string()
    } else {
        format!("Now: your own choice ({on} of {n} on)")
    };
    PageState { on, at_default, fl_exact, text }
}

// --- the defaults -------------------------------------------------------------------------------

/// On by default since 0.1.32 (visual only, no gesture, file or sound change).
pub const ON_SINCE_0132: &[&str] = &[
    "pianoRoll.chordHighlight",
    "playlist.trackInserts",
    "simple.projectName",
    "controlBar.liveScale",
    "playlist.midiDrop",
    "theme.tracksFromAccent",
    "plugins.recent",
    "plugins.oneRow",
    "browser.midiPreview",
    "browser.tabCompletes",
    "playlist.gainHandleFollowsView",
    "project.clipLaunchStrips",
    "playlist.routingHints",
];

/// On by default since 0.1.33: new extras that show nothing until used, or take no FL gesture.
pub const ON_SINCE_0133: &[&str] = &[
    "playlist.pinnedTracks",
    "general.emptyDoubleClick",
    "toolbar.meterValues",
    "toolbar.pinnedActions",
    "toolbar.keyboardMiddleClick",
    "playlist.headerRoom",
    "playlist.sliceEscape",
    "playlist.sliceHoverLine",
    "playlist.fileMarkerHints",
    "playlist.stretchSpeeds",
    "playlist.stretchGripOther",
    "markers.commands",
    "markers.range",
    "general.escClearsSelection",
    "plugins.latencyTransportOther",
    "playlist.dragMovesTracks",
    "editing.pasteOsFiles",
    "mixer.slotDragCopy",
    "rack.shiftDragSelection",
];

/// On by default since 0.1.34.
pub const ON_SINCE_0134: &[&str] = &[
    "audio.autoWarpDropClipLaunch",
    "browser.recentDownloads",
    "patterns.cloneKeepsNames",
];

/// On before 0.1.32 too: FL Studio's own behaviour, the Simple layout's loops and the stretched clips' loop.
pub const ON_BEFORE_0132: &[&str] =
    &["general.escCloses", "general.startPage", "simple.loopDetect", "general.stretchedClipsLoop"];

/// What FL Studio does: on for the two that are FL's own; every other extra off.
pub const ON_IN_FL_EXACT: &[&str] = &["general.escCloses", "general.startPage"];

/// The default of a new profile (and of an extra the user never set).
pub fn default_on(id: &str) -> bool {
    ON_SINCE_0132.contains(&id)
        || ON_SINCE_0133.contains(&id)
        || ON_SINCE_0134.contains(&id)
        || ON_BEFORE_0132.contains(&id)
}

/// The default through 0.1.31 (files without the user-set list).
pub fn default_on_before_0132(id: &str) -> bool {
    ON_BEFORE_0132.contains(&id)
}

/// The page's "FL-exact" button.
pub fn fl_exact_on(id: &str) -> bool {
    ON_IN_FL_EXACT.contains(&id)
}

// --- ui-options.txt -----------------------------------------------------------------------------

pub const USER_SET_KEY: &str = "extrasUserSet";

/// The ui-options.txt key of an extra ("ui-options.txt:shadeFadedAudio" -> "shadeFadedAudio"); empty when
/// the preference lives in another file.
pub fn ui_key_of(item: &Item) -> &str {
    const FILE: &str = "ui-options.txt:";
    item.settings_key.strip_prefix(FILE).unwrap_or("")
}

fn trimmed(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r'])
}

/// "key=value": the key and the value, trimmed (no '=': an empty key).
fn key_value(line: &str) -> (&str, &str) {
    match line.find('=') {
        Some(eq) => (trimmed(&line[..eq]), trimmed(&line[eq + 1..])),
        None => ("", ""),
    }
}

/// The ids in the saved user-set list.
pub fn parse_user_set(text: &str) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for part in text.split(',') {
        let id = trimmed(part);
        if !id.is_empty() {
            ids.insert(id.to_string());
        }
    }
    ids
}

pub fn user_set_text(ids: &BTreeSet<String>) -> String {
    ids.iter().cloned().collect::<Vec<_>>().join(",")
}

/// Loading ui-options.txt: reads the user-set list into `set` (or, from a file written before 0.1.32,
/// works it out from the values that differ from the old defaults), then puts each extra the user
/// never set at its default. `lines` are the file's lines, changed in place.
pub fn follow_defaults(lines: &mut [String], set: &mut BTreeSet<String>) {
    follow_defaults_with(lines, ITEMS, set);
}

pub fn follow_defaults_with(lines: &mut [String], items: &[Item], set: &mut BTreeSet<String>) {
    set.clear();
    let mut known = false;
    for line in lines.iter() {
        let (key, value) = key_value(line);
        if key == USER_SET_KEY {
            *set = parse_user_set(value);
            known = true;
        }
    }
    if !known {
        for item in items {
            let key = ui_key_of(item);
            if key.is_empty() {
                continue;
            }
            for line in lines.iter() {
                let (k, value) = key_value(line);
                if k == key && (value == "1") != default_on_before_0132(item.id) {
                    set.insert(item.id.to_string());
                }
            }
        }
    }
    for item in items {
        let key = ui_key_of(item);
        if key.is_empty() || set.contains(item.id) {
            continue;
        }
        let default = default_on(item.id);
        for line in lines.iter_mut() {
            let (k, value) = key_value(line);
            if k == key && (value == "1") != default {
                *line = format!("{key}={}", if default { "1" } else { "0" });
            }
        }
    }
}

/// Writing ui-options.txt: `text` is what is about to be written ("\nkey=value" lines); every extra
/// whose value there differs from its default joins `set`. Returns the line to append.
pub fn note_user_choices(text: &str, set: &mut BTreeSet<String>) -> String {
    note_user_choices_with(text, ITEMS, set)
}

pub fn note_user_choices_with(text: &str, items: &[Item], set: &mut BTreeSet<String>) -> String {
    let mut values = std::collections::BTreeMap::new();
    for line in text.split('\n') {
        let (k, value) = key_value(line);
        if !k.is_empty() {
            values.insert(k.to_string(), value.to_string());
        }
    }
    for item in items {
        let key = ui_key_of(item);
        if key.is_empty() {
            continue;
        }
        if let Some(v) = values.get(key) {
            if (v == "1") != default_on(item.id) {
                set.insert(item.id.to_string());
            }
        }
    }
    format!("\n{USER_SET_KEY}={}", user_set_text(set))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extras190am_extras_list() {
        let mut ids = BTreeSet::new();
        let mut keys = BTreeSet::new();
        for item in ITEMS {
            assert!(!item.id.is_empty() && !item.section.is_empty() && !item.title.is_empty() && !item.note.is_empty());
            assert!(ids.insert(item.id));
            assert!(keys.insert(item.settings_key));
            let colon = item.settings_key.find(':').unwrap();
            assert!(colon > 0 && colon + 1 < item.settings_key.len());
            let file = &item.settings_key[..colon];
            assert!(matches!(file, "ui-options.txt" | "midi-settings.txt" | "theme.lynxtheme"));
            assert!(item.note.ends_with('.'));
            assert!(item.note.contains("Also ") || item.note.contains("Its only switch is here."));
        }
        assert_eq!(ITEMS.len(), 106);
        for id in [
            "mixer.loudness",
            "mixer.usedOnly",
            "mixer.keepLostLinks",
            "mixer.followPlaylist",
            "playlist.automationLanes",
            "pianoRoll.songBarsRuler",
            "general.hoverValues",
            "playlist.trackInserts",
            "mixer.stripInserts",
            "playlist.dimUnselectedTracks",
        ] {
            assert!(ids.contains(id), "{id}");
        }
    }

    // tests/Extras190qkTests.inc
    #[test]
    fn extras190qk_default_lists() {
        let ids: BTreeSet<&str> = ITEMS.iter().map(|i| i.id).collect();
        let mut named = BTreeSet::new();
        for id in ON_SINCE_0132 {
            assert!(ids.contains(id) && named.insert(*id));
        }
        for id in ON_BEFORE_0132 {
            assert!(ids.contains(id) && named.insert(*id));
        }
        for id in ON_IN_FL_EXACT {
            assert!(ids.contains(id) && default_on_before_0132(id));
        }
        assert_eq!(ON_SINCE_0132.len(), 13);
        for id in ["pianoRoll.chordHighlight", "playlist.trackInserts", "simple.projectName", "controlBar.liveScale"] {
            assert!(default_on(id) && !default_on_before_0132(id) && !fl_exact_on(id));
        }
        for id in [
            "playlist.midiDrop", "theme.tracksFromAccent", "plugins.recent", "plugins.oneRow", "browser.midiPreview",
            "browser.tabCompletes", "playlist.gainHandleFollowsView", "project.clipLaunchStrips", "playlist.routingHints",
        ] {
            assert!(default_on(id) && !default_on_before_0132(id) && !fl_exact_on(id), "{id}");
        }
        for id in [
            "playlist.wheelZones", "editing.tempTools", "transport.wToStart", "detail.windowKey", "editing.muteKeyToggles",
            "editing.plainArrowsMove", "playlist.rulerSeeksAnyTool", "playlist.rangeEdits", "playlist.headerWidth",
            "playlist.pointerClick", "project.linkTracks", "mixer.followPlaylist", "mixer.keepLostLinks",
            "record.lastLoopPassPlays", "playlist.clipLanesFolded", "mixer.loudness", "midi.gamepad", "polyEdit.prepareOnOpen",
            "layout.trackOnly", "playlist.shadeFadedAudio", "general.hoverValues", "file.alwaysCollect", "export.noDialog",
            "editing.zoomAtSongPosition", "file.saveWindowAlways", "export.doneSound", "export.doneWindow",
            "audioEditor.wheelScrolls", "toolbar.grouped", "editing.zoomKeysLynx", "mixer.peakValues", "mixer.correlation",
            "playlist.dimUnselectedTracks", "browser.doubleClickAdds", "mixer.altClickDeletes", "editing.selectToolResizes",
            "pianoRoll.shiftSelectsInDraw",
        ] {
            assert!(!default_on(id) && !fl_exact_on(id), "{id}");
        }
        assert!(fl_exact_on("general.escCloses") && fl_exact_on("general.startPage"));
        assert!(!fl_exact_on("general.stretchedClipsLoop") && default_on("general.stretchedClipsLoop"));
        for item in ITEMS {
            assert_eq!(
                ui_key_of(item).is_empty(),
                matches!(item.id, "midi.gamepad" | "theme.softLook" | "theme.tracksFromAccent")
            );
        }
        assert!(!default_on("theme.softLook") && !fl_exact_on("theme.softLook"));
    }

    #[test]
    fn extras190qk_user_set_list_text() {
        assert!(parse_user_set("").is_empty());
        assert_eq!(parse_user_set(" a.b , c.d,,\r"), BTreeSet::from(["a.b".to_string(), "c.d".to_string()]));
        let set = BTreeSet::from(["z.z".to_string(), "a.a".to_string()]);
        assert_eq!(user_set_text(&set), "a.a,z.z");
        let back = parse_user_set(&user_set_text(&BTreeSet::from(["x.y".to_string(), "p.q".to_string()])));
        assert_eq!(back, BTreeSet::from(["x.y".to_string(), "p.q".to_string()]));
    }

    #[test]
    fn extras190qk_a_0131_profile_follows_the_new_defaults() {
        let mut lines: Vec<String> = [
            "typingPiano=1", "wheelZones=1", "shadeFadedAudio=0", "hoverValues=0", "prChordHighlight=0",
            "trackInserts=0", "simpleProjectName=0", "liveScaleControl=0", "escClosesWindows=0", "startPage=1",
            "stretchedClipsLoop=1", "tempTools=0", "pointerClickButton=0", "pointerClick=0",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut set = BTreeSet::new();
        follow_defaults(&mut lines, &mut set);
        assert_eq!(set, BTreeSet::from(["general.escCloses".to_string(), "playlist.wheelZones".to_string()]));
        let after = [
            "typingPiano=1", "wheelZones=1", "shadeFadedAudio=0", "hoverValues=0", "prChordHighlight=1",
            "trackInserts=1", "simpleProjectName=1", "liveScaleControl=1", "escClosesWindows=0", "startPage=1",
            "stretchedClipsLoop=1", "tempTools=0", "pointerClickButton=0", "pointerClick=0",
        ];
        assert_eq!(lines, after.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let text = "\nwheelZones=1\nshadeFadedAudio=0\nescClosesWindows=0\ntempTools=0";
        assert_eq!(note_user_choices(text, &mut set), "\nextrasUserSet=general.escCloses,playlist.wheelZones");
    }

    #[test]
    fn extras190qk_the_users_choice_stays() {
        let mut lines: Vec<String> = ["trackInserts=0", "prChordHighlight=0", "extrasUserSet=playlist.trackInserts"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut set = BTreeSet::new();
        follow_defaults(&mut lines, &mut set);
        assert!(lines[0] == "trackInserts=0" && lines[1] == "prChordHighlight=1");
        assert_eq!(set, BTreeSet::from(["playlist.trackInserts".to_string()]));
        let mut reset: Vec<String> = ["trackInserts=0", "wheelZones=1", "extrasUserSet="]
            .iter()
            .map(|s| s.to_string())
            .collect();
        follow_defaults(&mut reset, &mut set);
        assert!(reset[0] == "trackInserts=1" && reset[1] == "wheelZones=0" && set.is_empty());
        set = BTreeSet::from(["playlist.trackInserts".to_string()]);
        assert_eq!(
            note_user_choices("\ntrackInserts=1\nprChordHighlight=0\nwheelZones=0", &mut set),
            "\nextrasUserSet=pianoRoll.chordHighlight,playlist.trackInserts"
        );
        set.clear();
        assert_eq!(note_user_choices("\npointerClick=1\npointerClickButton=0", &mut set), "\nextrasUserSet=");
        let mut none: Vec<String> = Vec::new();
        follow_defaults(&mut none, &mut set);
        assert!(none.is_empty() && set.is_empty());
    }

    #[test]
    fn extras190ro_mixer_extras_off_again() {
        assert!(!default_on("mixer.peakValues") && !default_on("mixer.correlation"));
        assert!(!default_on_before_0132("mixer.peakValues") && !fl_exact_on("mixer.correlation"));
        let mut followed: Vec<String> = ["mixerPeakValues=1", "mixerCorrelation=1", "trackInserts=0", "extrasUserSet=playlist.trackInserts"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut set = BTreeSet::new();
        follow_defaults(&mut followed, &mut set);
        assert_eq!(followed, ["mixerPeakValues=0", "mixerCorrelation=0", "trackInserts=0", "extrasUserSet=playlist.trackInserts"]);
        let mut chosen: Vec<String> = ["mixerPeakValues=1", "mixerCorrelation=1", "extrasUserSet=mixer.peakValues"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        follow_defaults(&mut chosen, &mut set);
        assert!(chosen[0] == "mixerPeakValues=1" && chosen[1] == "mixerCorrelation=0");
        let mut old: Vec<String> = vec!["wheelZones=0".to_string()];
        follow_defaults(&mut old, &mut set);
        assert!(old == vec!["wheelZones=0".to_string()] && set.is_empty());
        assert_eq!(
            note_user_choices("\nmixerPeakValues=1\nmixerCorrelation=0", &mut set),
            "\nextrasUserSet=mixer.peakValues"
        );
    }

    #[test]
    fn extras190ro_dim_unselected_off_again() {
        assert!(!default_on("playlist.dimUnselectedTracks") && !default_on_before_0132("playlist.dimUnselectedTracks"));
        let mut followed: Vec<String> = ["dimUnselectedTracks=1", "darkenMutedTracks=1", "extrasUserSet=playlist.trackInserts"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut set = BTreeSet::new();
        follow_defaults(&mut followed, &mut set);
        assert!(followed[0] == "dimUnselectedTracks=0" && followed[1] == "darkenMutedTracks=0");
        let mut chosen: Vec<String> = ["dimUnselectedTracks=1", "extrasUserSet=playlist.dimUnselectedTracks"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        follow_defaults(&mut chosen, &mut set);
        assert!(chosen[0] == "dimUnselectedTracks=1" && set.contains("playlist.dimUnselectedTracks"));
        set.clear();
        assert_eq!(note_user_choices("\ndimUnselectedTracks=1", &mut set), "\nextrasUserSet=playlist.dimUnselectedTracks");
    }

    #[test]
    fn extras190ti_darken_switched_off_tracks_off() {
        assert!(!default_on("playlist.darkenMutedTracks") && !default_on_before_0132("playlist.darkenMutedTracks"));
        let mut followed: Vec<String> = ["darkenMutedTracks=1", "extrasUserSet=playlist.trackInserts"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut set = BTreeSet::new();
        follow_defaults(&mut followed, &mut set);
        assert_eq!(followed[0], "darkenMutedTracks=0");
        let mut chosen: Vec<String> = ["darkenMutedTracks=1", "extrasUserSet=playlist.darkenMutedTracks"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        follow_defaults(&mut chosen, &mut set);
        assert_eq!(chosen[0], "darkenMutedTracks=1");
    }

    // Optionsux190qx.inc: every extra's area is in the page's order; the visual ids are extras.
    #[test]
    fn optionsux190qx_extras_grouped_by_area_and_previewed() {
        for item in ITEMS {
            assert!(section_rank(item.section) < SECTION_ORDER.len(), "area missing for {}", item.id);
        }
        assert_eq!(section_rank("Mixer"), 8);
        assert!(section_rank("Playlist") < section_rank("Mixer"));
        assert_eq!(section_rank("Not an area"), SECTION_ORDER.len());
        for id in VISUAL_IDS {
            assert!(ITEMS.iter().any(|i| i.id == *id), "visual id not an extra: {id}");
        }
        assert_eq!(VISUAL_IDS.len(), 18);
    }

    // UxTracks190tpTests.inc, AudioEdit190stTests.inc
    #[test]
    fn uxtracks190tp_and_audioedit190st_visual_extras() {
        assert!(!is_visual("playlist.dragMovesTracks") && !is_visual("editing.pasteOsFiles"));
        assert!(is_visual("playlist.sliceHoverLine") && !is_visual("playlist.sliceEscape"));
    }

    // SettingsPages.cpp ExtrasPage::refresh
    #[test]
    fn the_extras_page_says_where_its_switches_stand() {
        let items: Vec<Item> = ["general.escCloses", "simple.loopDetect"]
            .iter()
            .filter_map(|id| ITEMS.iter().find(|i| i.id == *id).copied())
            .collect();
        assert_eq!(items.len(), 2);
        // every switch at its default
        let recommended = page_state(&items, default_on);
        assert_eq!((recommended.on, recommended.at_default, recommended.fl_exact), (2, 2, 1));
        assert_eq!(recommended.text, "Now: Recommended (2 of 2 on)");
        // every switch as FL has it
        let fl = page_state(&items, fl_exact_on);
        assert_eq!((fl.on, fl.at_default, fl.fl_exact), (1, 1, 2));
        assert_eq!(fl.text, "Now: FL-exact");
        // neither
        let own = page_state(&items, |id| id == "simple.loopDetect");
        assert_eq!((own.on, own.at_default, own.fl_exact), (1, 1, 0));
        assert_eq!(own.text, "Now: your own choice (1 of 2 on)");
        // an empty page is "Recommended"
        assert_eq!(page_state(&[], |_| false).text, "Now: Recommended (0 of 0 on)");
    }

    // SettingsPages.cpp ExtrasPage::withoutLynxMark
    #[test]
    fn the_extras_caption_drops_lynxs_mark() {
        assert_eq!(without_lynx_mark("Loudness meter beside the Master (LYNX)"), "Loudness meter beside the Master");
        assert_eq!(without_lynx_mark("Sections lane (LYNX)   "), "Sections lane");
        assert_eq!(without_lynx_mark("(LYNX)"), "");
        assert_eq!(without_lynx_mark("Keep existing pattern names when cloning"), "Keep existing pattern names when cloning");
        assert_eq!(without_lynx_mark("A (LYNX) B"), "A (LYNX) B");
        assert_eq!(without_lynx_mark("lowercase (lynx)"), "lowercase (lynx)");
    }
}
