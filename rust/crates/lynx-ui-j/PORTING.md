# lynx-ui-j porting notes

The C++ this crate owns is `src/ui/AutomationUi.cpp` (2,993 lines), `src/ui/AutomationUi.h`,
`src/ui/EventEditor.cpp/.h` and `src/ui/MaximusCurveEditor.inc` (393 lines). Most of it is JUCE components, menus,
windows, knobs and painting; this crate ports the decisions they make. The JUCE pieces stay host glue.

`cargo test -p lynx-ui-j` is green (76 tests).

## Ported

### Automation editor and clip window (`src/ui/AutomationUi.cpp`, `automation` module)
- `automation_targets`: a clip's target links, else its one target, none for a live controller link.
- `point_value_text`: a point as percent, or BPM for a tempo target.
- `point_memory` / `PointMemory`: FL's remembered mode and tension for the next new point.
- `point_menu_header`: "Point 2/14".
- `MODE_ORDER` / `mode_items`: FL's 13 curve modes in the point menu's order, with the ticked and enabled state.
- `automation_line_to` (+ `PathSink`): the curve polyline keeps Hold / Stairs / Pulse jumps square.
- `convert_to_events`: FL's "Convert target to events in the current pattern": the clip read at every tick up to
  its last point, one event per change (into `lynx_core::song::automation::PatternEvents`).
- `add_automation_clip` / `add_unlinked_automation_clip` / `add_automation_lane`: creating the clip, its Playlist
  clip (via `lynx_core`'s `autoclipplace`) and an automation lane (via `autolanes`).
- `describe_target`: the readable target name for the core cases (channel / mixer volume, pan and adjustment,
  channel and effect parameters, pitch, MIDI controls, Dashboard / Voltage / Sampler / Synth parameters, tempo,
  crossfader, modulator macro, VCA, mixer send, effect mix).
- `target_value_text_at` / `describe_target_value`: the value in the control's own unit (pitch cents, MIDI 0…127,
  a hosted plugin's text with its label) through the `PluginParams` host, with the app's `lasttweak::valueText`
  fallback.

### Plot geometry (`AutomationEditor`, `editor` module)
- `Geometry`: tick ↔ x, value ↔ y, point positions, the tension handle (hidden under 20 px), point and handle hit
  tests.
- `snap`, `clamp_drag_tick`, `tension_sign`, `dragged_tension`, `zoom_limits`, `zoom_anchored`.
- `lfo_speed_text`, `mod_rate_text`: the LFO speed and modulator rate knob texts.

### Target links panel (`TargetLinksPanel`, `target_links` module)
- `TargetLinks`: the listed targets and names, the selected row, the seven FL buttons and their enabled state,
  Add mode (one link per tweaked control), Animate's wiggle (`wiggle_step`, `timer_step` with `apply_target_values`),
  Remove, Locate, Edit settings, Select clips and Convert to the current pattern's events.
- `Wiggle`: FL's up-and-back move of the control, outside the undo history.

### Controllers and links (`controllerOutputs` / `linkToController`, `controllers` + `clip_links` modules)
- `controller_outputs`: Dashboard and Controller channels (Keyboard Controller: one output, else eight),
  Formula / X-Y / X-Y-Z / Control Surface / Peak Controller slots and the "Automation clips" group.
- `link_to_controller`: replaces an old live link, or links a clip with / without removing conflicts.
- `clip_links::{linkable, drives, clip_driving, link, unlink}`: the clip target model (FL's "Remove conflicts").

### Modulators (`ModulatorsPanel` / `ModulatorRow`, `modulation` module)
- `next_modulator_name`, `host_for`, `is_hosted_target`, `can_modulate`, `new_route`, `make_modulator`,
  `add_modulator`: names, place, kind defaults, first route and insertion into the Song.
- `SHAPE_NAMES`, `KIND_NAMES`, `BASE_NAMES`, `RATES`: the combo boxes' entries.
- `mod_noise`, `modulator_output`, `step_output`, `deterministic`: the waveform, the step / random output with
  glide / smoothing and the repeatability rule.
- `modenv::{State, envelope, follow}`: the ADSR envelope and the envelope follower's state.
- `ModulatorRow` decisions: `insert_label`, `channel_label`, `place_name`, `mod_wanted_height`, `ModRowControls` /
  `mod_row_controls`, `host_options` / `selected_host_id` / `host_from_id`, `source_options` / `selected_source_id` /
  `source_from_id`, `step_from_point`, `scope_caption`, and the knob text formatters (`ms_text`, `pct_text`,
  `hz_text`, `phase_text`, `gain_text`, `depth_text`).

### Maximus curve editor (`src/ui/MaximusCurveEditor.inc`, `curve_editor` module)
- `CurvePoint`, `Area`, `level_at`, `position`, `mouse_value`.
- `point_at`, `handle_position`, `handle_at`.
- `add_point`, `move_point`, `remove_point` (the first and last points stay), `tension_sign`, `dragged_tension`.
- `curve_type_supported`, `curve_shape`: the segment shapes through FL's shared envelope law
  (`lynx-core::flcurve`, the segment that ends at a point carrying its mode and tension), empty for a type the
  Maximus engine does not play.
- `curve_level_text`: the axes as dB ("+0.0 dB", "-inf dB").

### Maximus state layout (`src/core/MaximusFx.cpp` + `src/core/HarmlessFx.cpp`, `maximus_state` module)
- `pack` / `unpack`: LYNX's "LXM X" header (version, build, mix) around FL's Maximus state.
- `envelope_span`, `maximus_curve`, `with_maximus_curve`: FL's 8 envelope maps (12-byte header, 24-byte points, 20-byte
  trailer), read and written bit for bit when a point did not move.
- `curve_for_editing`, `with_curve`, `curve_points`: the editor's cumulative curve per band, write → read → write
  identical.
- `state_params`, `state_param_index`, `state_param`, `with_state_param`: FL's 59 parameters with their ranges and
  defaults (7 global, then 4 bands × 13).
- `state_param_text`: FL's value texts (Hz, slopes, ms time law, gains, saturation mode, envelope modes...).
- `selected_band`: the band FL's editor had selected.

### Widgets and rendering (`widgets` + `editor` modules)
- `editor_layout`: the editor's tab row, LFO button, LFO bar, five knob boxes, MUL and options arrow rectangles.
- `target_links_layout`, `target_row_bounds`: the Target links panel's caption, seven buttons and list rows.
- `point_paint`, `point_roles`, `curve_paint`: point radii and halo, colour roles, and what the curve drawing does
  in each mode (fill under it, the amplitude line / region in LFO mode), the handle size / stroke and the alphas.
- `TAB_ROW_HEIGHT`, `EDITOR_CAPTION_WIDTH`, `LFO_ARROW_ROW`, `lfo_bar_height`, `plot_area`, `Cursor`, `cursor_for`,
  `point_radius`, `HANDLE_RADIUS`, the curve stroke widths.

### Menus, dialogs and look (`menus` module)
- `point_menu`, `curve_menu`, `lfo_options_menu`: the point menu (Delete, FL's Mode block, Copy / Paste / Type in
  value, Straight segment, Whole curve), the whole-curve items and the LFO option ticks, as `MenuRow` data.
- `scale_values_dialog`, `type_value_dialog`, `scaled_values`: the dialogs' texts / fields and the scale command.
- Target links panel facts: `PANEL_HEIGHT`, `CAPTION_HEIGHT`, `BUTTON_WIDTH`, `BUTTONS_LEFT`, `ROW_HEIGHT`,
  `BUTTON_HINTS`, `button_bounds`, the Add mode notice texts and the settings key.

### Event editor rule (`event_rules` module)
- `bipolar_target`: the complete C++ `bipolarTarget` rule (pan, Levels offsets except volume, pitch bend), and a
  regression test showing where `lynx-platform::event_editor::bipolar` still differs.

### Host traits and plugin parameters (`host` + `plugin_params` modules)
- `SongHost`, `PluginParams`, `EffectNamer`, `AutomationWindows`, `TargetValueHost`: the engine, plugin parameter,
  effect registry and window calls the models above need. The app implements them; no JUCE type crosses here.
- `PluginModelEffectNames`: the real `EffectNamer`, from `lynx-pluginmodel`'s layout registry (`Layout::fl`), with
  `VariantEffectNames` as the fallback for kinds without an FL layout.
- `PluginParameter`: JUCE's parameter model: `ParameterMetadata` (name, unit label, min / max / default), value,
  normalisation, display text, gesture state (`begin_gesture` / `change_gesture` / `end_gesture`), and native state
  read / write through `lynx-pluginmodel::pluginlayout`.
- `PluginInstance`: a native effect's parameters by index (named and ranged by the layout registry), its FL state,
  `set_state`, `parameter_state` and the gesture calls; it implements `PluginParams`.
- `NoControlText`: a host with no LYNX control text.

## Reused (not duplicated)
- `lynx-platform::event_editor`: the event editor's model from `EventEditor.cpp` was already ported; only the
  missing bipolar rule is completed in `event_rules`.
- `lynx-core::midicontrols::param_name`: the MIDI CC / aftertouch / pitch-bend label from `midiParamLabel`.
- `lynx-core::typedvalue::typed_automation_value`: "Type in value..." parsing (`Q1b190rxTests.inc`).
- `lynx-core::flcurve`: the curve laws, mode names and the Maximus segment shapes (`Curves190bwTests.inc`).
- `lynx-core::song::automation`: `Automation`, `AutomationTarget`, `AutomationPoint`, `AutomationLfo`,
  `PatternEvents`, curve evaluation, point insert / erase / mode / tension.
- `lynx-core::song::playlistops::{autoclipplace, autolanes}`: where a new automation clip / lane goes.
- `lynx-core::song::{voltage, samplerparam, synthparams, controlsurface}`: the instrument parameter names.
- `lynx-core::song::links`: `Modulator`, `ModRoute`, `ModKind`, `ModShape`.
- `lynx-pluginmodel::pluginlayout`: the effect layout registry: parameter names / counts, state ↔ 0..1 mapping
  (`param_name`, `param_count`, `state_index`, `state_value01`, `state_raw`), and effect names via `Layout::fl`.

## Local core models (documented boundaries)
These live here because `lynx-core` does not carry them yet; they move there when it ports them.
- `cliplinks` (`core/ClipLinks.h`).
- `parse_keyboard_controller` / `default_keyboard_controller` (`core/FlSynths.h`).
- `xy_axes` / `is_xy_controller` (`core/XyController.h`).
- `mod_noise` / `modulator_output` / `step_output` / `deterministic` / `modenv` (`core/Song.cpp`'s `Modulator`).
- `make_modulator` / `can_modulate` / `is_hosted_target` (`Modulator::make`, `canModulate`, `isHostedTarget`).
- `maximus_state` (`MaximusFx.cpp` / `HarmlessFx.cpp`): the Maximus state layout, parameter table and value texts.

## Remaining
- The real plugin instances: `PluginInstance` is the testable model; the JUCE `AudioProcessorParameter` objects and
  their host notifications come from the app through `PluginParams`.
- The effect name registry accessor: `lynx-pluginmodel` keeps `effect_name` crate-private, so `PluginModelEffectNames`
  uses `Layout::fl` (and the variant name when a kind has no layout).
- JUCE's actual menus, dialogs, painting and layout: their decisions are data in `menus` / `editor`, the widgets
  stay host glue.
- The modulators' UI-only timer / repaint flow and the engine's application of the wiggle values (the host's
  `apply_target_values`).
