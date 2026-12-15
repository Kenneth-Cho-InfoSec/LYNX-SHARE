# lynx-ui-b porting notes

The C++ UI components this crate owns are about 64,000 lines together (with their headers), most of it JUCE
painting, window management and engine wiring. This crate ports their non-drawing decisions; the JUCE component and
the final `juce::Graphics` calls stay the host behind `render::RenderHost`.

`cargo test -p lynx-ui-b` is green (219 tests).

## Ported

### Channel Rack (`src/ui/ChannelRackComponent.cpp` + the helpers it uses)
- `rack::zip` from `core/RackZip.h`: zipped channel strips, bar hit test, bar shading. Tests from
  `tests/Details190mkTests.inc`.
- `rack::filter` from `core/RackFilter.h`: All / Unsorted / Audio views, shown names, clamping, keeping a selection
  shown. Tests from `tests/Issues190oqTests.inc` and `tests/Q1c190rzTests.inc`.
- `rack::layout` from `core/RackLayout.h`: the "+ add channel" box.
- `rack::selection` from `ChannelSelection` in `core/RackOps.h`: select / toggle / extend / select all / clamp.
- `rack::group` from `core/RackGroup.h`: multi-selection gestures and the group value follow. Test from
  `tests/Round190utTests.inc`.
- `rack::loops` from `core/ChannelLoops.cpp`: loop points, effective settings, loop lengths, pattern expansion,
  burning, channel remap. Tests from `tests/Rack165Tests.inc`.
- `rack::automation` from `core/RackAutomation.h`: automation clip rows, their gaps, ordering, filter views, moving
  rows and passing them. Tests from `tests/RackAutomation190ooTests.inc`.
- `channel_rack::ChannelRack`: row geometry (row Y with automation rows, zipped strips and the graph lane), row and
  step bounds, area hit test, filter stepping, button width, zipped channels, loop column, paint drag, selector
  clicks, relative/all selection, moving / cloning / deleting the selected channels, mute / solo lock / swing mix.

### Browser (`src/ui/BrowserComponent.cpp`)
- `browser::view` from `core/BrowserView.cpp`: content filters, file listing, the saved view text, type groups,
  folder-name hiding, merged roots. Tests from `tests/BrowserView163Tests.inc`.
- `browser::user_folders` from `core/UserFolders.h`. Test from `tests/Issues190llTests.inc`.
- `browser::component::Browser`: six tabs (and the Clip-launch layout's Live categories), content filter / root
  visibility, search box state, row stepping (Shift steps skip folders), F3 find, folder open/parent, load, the
  navigation history (max 64) and user folders.

### Mixer (`src/ui/MixerComponent.cpp`)
- `mix::mixer_ops` from `core/MixerOps.h`: the Current track, last insert, neighbour selection, "Show only used
  inserts" and its delete bookkeeping. Tests from `tests/Issues190nqTests.inc` and `tests/UsedOnly190amTests.inc`.
- `mix::mixer_ops` also ports `move_tracks`, `swap_tracks`, `delete_track`, `delete_tracks`, `trim_unused_tracks`
  and the track-reference remap (channels, VCA members, Playlist tracks, sends, effect sidechains / sends / Patcher
  outputs, automation targets and live sources). Tests from `tests/Mixer168hTests.inc`.
- `mix::mixer::MixerState`: strip selection, docked strip layout with hidden inserts and separators, pinned dock
  offsets, strip x, the add strip, mute / solo / arm, the all-mute / all-solo restore, and `move_selected`,
  `delete_selected_tracks` and `trim_unused_tracks`.
- `track_inserts` from `core/TrackInserts.h`: the linked header's insert-effects list rows, hit test, drop position
  and next free Mixer slot. Tests from `tests/Issues190htTests.inc`.
- `strip_inserts` from `core/StripInserts.h`: the Mixer strips' effects list (on by default: off), its shown layouts,
  row count, height, FL's Extra large geometry and hits. Tests from `tests/Rackmix190ioTests.inc` and
  `tests/Livefix190jdCTests.inc`.

### Playlist (`src/ui/PlaylistComponent.cpp`)
- `playlist::PlaylistState`: the view (pixels per tick, scroll, track mapping via `lynx-platform`'s
  `playlist_view`), clip selection, pattern-clip selection, zoom to ticks / all / selection, time selection.
- `picker_selection` from `core/PickerSelection.h`: the Playlist picker's multi-selection (plain / Ctrl-toggle / Shift-range left clicks, right-click rules, clamping to live patterns) and FL's multi-pattern render plan with its skipped-pattern warnings. Tests from `tests/Gap169kTests.inc` (the plan/warning half; the `QuickRender` apply half stays with its own crate).
- `folder_drag` from `core/FolderDrag.h` and the `moveFolder` edit of `core/NoteEdit.cpp`: the Alt+drag drop place and
  level of a Playlist track with its folder, and the move itself with the clips following. Tests from
  `tests/Folders190jfTests.inc`.
- `folder_edit` from `core/NoteEdit.cpp` (nested folders' collapse, group with above / ungroup, nest / unnest), `core/ArrangeOps.h` (`groupOf`) and
  `core/PlaylistTrackOps.cpp` (`setAllGroupsCollapsed`), plus a clone wrapper over `lynx-core`'s `pltracks::cloneTracks`.
  Tests from `tests/Folders190jfTests.inc`.
- `playlist::DragState` / `DragMode` / `DragResult`: the clip drag set against `playlist_view` and the real `Clip`s:
  move, resize, trim left, slip, stretch, band select, lasso, zoom range, fade in / out, crossfade, duplicate and
  clone (Alt / Ctrl), paint, knife, erase and mute.

### Warp markers and commands (`src/core/WarpEdit.h`, `src/core/WarpTools.h`)
- `warp`: marker editing (ensure / sync length / add / move / remove / clear, played and editable markers, the
  clip tick of a beat, the clip's channel copy) and Live's warp commands (segment tempo, x2 / ÷2 on markers and the
  clip, set 1.1.1 here, Warp From Here, N-bar loop, insert markers, quantize). Tests from
  `tests/AlsImport175aTests.inc` and `tests/Warp190cgTests.inc`. The offline stretcher itself is `lynx-engine`'s.

### Main window (`src/ui/MainComponent.cpp`)
- `main_component`: the focused key context, the plain-key test, the Play / Pattern switch, panel show / hide /
  toggle and the Channel Rack fit width.

### Channel Rack menu, MIDI import and freeze
- `rack::ops` from `core/RackOps.cpp`: "Cut itself" and the cut group text.
- `rack::freeze`: the frozen hint, the edit refusal, the menu targets, the batched freeze plan with the refused
  channels named, the menu labels and unfreezing (handing back the stems).
- `rack::midi_import`: the MIDI import guards (no channel / no pattern / frozen / unreadable / no notes) and the import
  into a channel, using `lynx-midi`'s ported parser and importer.
- `rack::channel_menu`: the channel menu as data (header, main channel items, freeze entries, sampler / synth
  settings, arpeggiator submenu, step clipboard / fills / rotate, Burn MIDI, Loop point, move / sort / group) and the
  engine-dependent submenus behind the `MenuHost` trait (Insert / Replace, MIDI devices and the Receive notes
  submenu, plugin parameters).

### Browser tags and collections (`src/core/BrowserTags.h`, `src/core/BrowserCollections.h`)
- `browser::tags`: the user tag store, name cleanup and splitting, Any/All filtering with the tag tree, rename /
  delete / move with files, the settings text, the tag tree, the search box's Tab completion and `#tag` words. Tests
  from `tests/Browser190izTests.inc`.
- `browser::collections`: the seven collections, their names / colours / visibility, item masks, number-key
  toggling, collection-name search, the settings text and the old starred file. Tests from
  `tests/LiveBrowser190ceTests.inc`.

### Painting and windows as data
- `render::DisplayList` records a component's drawing commands (`Draw::FillRect` / `StrokeRect` / `Text`) and
  `render::WindowSpec` carries a window's title, size and flags; `ChannelRack::paint_row` turns a rack row into such
  commands (background, controls, name, selector, lit / idle step keycaps).

### Browser menus, dialogs and history
- `browser::menu`: the options menu as data (search, navigation history, actions, structure, content filter, file
  types, hidden folders, folders window, preview / auto-hide switches) and `history_delta`.
- `browser::dialogs`: the dialog contents as data (hide folder names, folders panel title / note / Show all state,
  file type rows) over `browser::view`'s parsers.
- `browser::double_click` from `core/BrowserDoubleClick.h`: whether a double click on an audio file adds it (FL
  previews, Live/Clip-launch adds, the `browser.doubleClickAdds` extra). Test from `tests/Issues190seTests.inc`.
- `browser::send` from `core/BrowserSend.h`: the "Send to selected channel or focused plugin" decision and FL's
  5-second preview range, cap and 10 ms fade. Tests from `tests/Browser190izTests.inc` plus edge cases of the
  C++ arithmetic (one-frame files, the exact 5 s boundary, zero rate / length, the fade's minimum).
- `browser::component`: the navigation history (`note_location` / `walk_history`, 64 entries) and the row keys.
- `playlist::RulerDrag`: the ruler's time-selection press / drag / release, following `lynx-platform`'s
  `ruler_gestures` (select, adjust an edge, move the selection).

### Track headers (`src/ui/PlaylistComponent.cpp` / `src/core/TrackHeaderGestures.h` / `src/core/TrackMoveDrag.h`)
- `track_header`: header selection / range / resize-band / side-strip rules and the resize drag state. Tests from
  `tests/Issues190ftTests.inc` and `tests/FlFacts190gwTests.inc`.
- `track_move_drag`: whether a plain header drag starts a track move (the `playlist.dragMovesTracks` extra, Alt, and the
  Simple-layout exception). Test from `tests/UxTracks190tpTests.inc`.
- `track_icon_scale`: big centred watermark icon sizing, insert-effects column area and 0.85 RGB shading (`core/TrackIconScale.h`). Tests from `tests/Issues190ngTests.inc` and `tests/Bugs190nqTests.inc`.

### Playlist & Mixer interaction helpers
- `mix::second_click` (`core/SecondClick.h`): mixer insert slot double-click slop and timeout across popup menus. Test from `tests/Issues190lwTests.inc`.
- `middle_ellipsis` (`core/MiddleEllipsis.h`): width-balanced `".."` middle ellipsis for rack/mixer/playlist labels. Test from `tests/Rackmix190ioTests.inc`.
- `wheel_zones` (`core/WheelZones.h`): scroll-over-headers / zoom-over-arrangement wheel routing. Test from `tests/Workflow190iuTests.inc`.
- `slice_extras` (`core/SliceExtras.h`): Slice tool escape-cancels / hover-line settings and guide colours. Test from `tests/AudioEdit190stTests.inc`.
- `arrow_keys` (`core/ArrowKeys.h`): plain arrow scroll vs selection move rule and Piano roll step constants. Test from `tests/Details190tbTests.inc`.
- `hover_readout` (`core/HoverReadout.h`): FL 2026 hint-bar `bar:step:tick` position/length, ruler clock and key readouts. Test from `tests/Details190tbTests.inc`.
- `esc_close` (`core/EscClose.h`): Esc closing focused panel / clearing selection first. Tests from `tests/Issues190ngTests.inc` and `tests/Details2_190tdTests.inc`.

### Small UI helpers and switches
- `auto_scan_policy` (`core/AutoScanPolicy.h`): when LYNX starts a full background plugin scan by itself. Test from `tests/Relfix190fpTests.inc`.
- `zoom_anchor` (`core/ZoomAnchor.h`): the zoom anchor extra (keep the song position in place while in view). Test from `tests/Issues274_190qrTests.inc`.
- `knob_wheel` (`core/KnobWheel.h`): the mouse-wheel-on-knobs mode, clamping and Ctrl rules. Test from `tests/SmallBugs190srTests.inc`.
- `marker_jump` (`core/MarkerJump.h`): marker numbering for the 1-9 keys and which key presses ask for one. Test from `tests/PlaylistView190soTests.inc`.
- `mixer_route_arrow` (`core/MixerRouteArrow.h`): FL's route-arrow states and "Send in use". Test from `tests/Rackmix190ioTests.inc`.
- `paint_template` (`core/PaintTemplate.h`): a clicked clip as the Pencil / Brush template, its matching and painting. Tests from `tests/U190heTests.inc`.
- `live_scale_control` (`core/LiveScaleControl.h`): the three-part scale control's geometry and hit parts. Test from `tests/Lanes190ooTests.inc`.
- `selection_rename` (`core/SelectionRename.h`): F2 rename / colour spread over the selection for Mixer, Playlist tracks and channels. Tests from `tests/Issues190llTests.inc`.
- `paste_place` (`core/PastePlace.h`): where Ctrl+V lands per layout (FL view/anchor rule, Live insert marker, BandLab playhead), with bars from a closure. Tests from `tests/Issues190mqTests.inc`.
- `signature_edit` (`core/SignatureEdit.h`): Simple-layout time-signature changes (set / remove / read at a tick, start box). Test from `tests/Sections190olTests.inc`.
- `mute_keys` (`core/MuteKeys.h`), `slot_alt_click` (`core/SlotAltClick.h`), `view_extras` (`core/ViewExtras.h`) and `transient_nav` (`core/TransientNav.h`): the Alt+M toggle, Alt+click deletes-insert, Playlist view switches and Tab-to-transient navigation.
- `activity_light` (`core/ActivityLight.h`): the Channel Rack selector's note-activity light — strike counter priming, bright at note-on, held dimming, release fade, steady mode with animations off, drawn shade. Test from `tests/Details190ihTests.inc`.
- `undo_keys` (`core/UndoKeys.h`): the two undo shortcuts in both modes (toggle vs alternate), redo, the alternate-mode default/settings migration, and the FL/Live Edit-menu items with their current keys. Tests from `tests/Undo190bTests.inc` and `tests/Undo190mzTests.inc` (the key-map tests stay with `lynx-platform`'s key map).
- `new_clip_colours` (`core/NewClipColours.h`): new audio-clip/automation clips taking a random note colour when the theme switch is on — the global state, seeded `minstd_rand` pick with forced alpha, and colouring of what an edit added. Test from `tests/Issues190odTests.inc`.

## Reused from lynx-platform
`playlist_view` (track heights, tick/pixel mapping, clip rectangles and hit test), `playlist_points`,
`playlist_range`, `mixer_layout`, `mixer_rows_view`, `search_query`, `window_places`.

## Remaining
The rest of the five components is still with the host: JUCE painting and layout of the strips / clips / rack, plugin
and channel editor windows, file drag and drop, sample preview playback, the engine edit calls (undo gestures,
structural edits), and the Playlist's remaining header/clip drag wiring (the clip drags, ruler time selection, region-loop drag,
track-header selection/resize drag and track-move decision are ported). The Channel Rack menu's Euclidean fill and MIDI import windows, the Browser's collection / tag
panel widgets, the MIDI import window itself and the freeze render stay the host's, as do the plugin and channel
windows; `rack::channel_menu::MenuHost` is the documented seam for the engine-dependent submenus.
