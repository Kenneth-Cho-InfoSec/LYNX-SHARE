# lynx-ui-l porting notes

C++ sources: `src/ui/Plugin*`, `Wrapper*`, `Effects*`, `Mixer*` (owned subset). Rust: this crate only.

## Already ported elsewhere (skipped here)

| C++ | Rust |
|-----|------|
| `PluginHeader.cpp` (slot grid, hit parts, preset bar, A/B undo) | `lynx-platform/src/plugin_header.rs` |
| `WrapperMenu.h` (the wrapper ▸ menu structure) | `lynx-platform/src/wrapper_menu.rs` |
| `MixerRowsView.cpp` (rows: divider, row, meter, M/S, fader) | `lynx-platform/src/mixer_rows_view.rs` |
| `MixerComponent.cpp` fader-rail math (`faderRailStepTowards`, hold steps) | `lynx-core/src/song/meter.rs` |
| `core/PluginCatalog.cpp` (`combinedBits`) | `lynx-platform/src/plugin_catalog.rs` |
| `core/Preferences.cpp` plugin filtering/sorting (`visiblePlugins`) | `lynx-core/src/preferences.rs` |
| `core/PluginLayout.*`, `RemoteMap.*` | `lynx-pluginmodel` |
| `core/TrackInserts.h` (effect rows, next free slot) | `lynx-platform/src/track_inserts.rs` |
| `MixerComponent`'s `EffectsPanel` model (owned by `lynx-ui-f`) | `lynx-ui-f/src/effects_panel.rs` |

`MixerComponent.cpp` itself and the `Mixer*` files owned by `lynx-ui-f` are out of scope here.
There are no `Effects*` files under `src/ui` in this tree.

## Core models ported here (they belong to `lynx-core`, which lacks them yet)

- `dropouts.rs` ← `core/Dropouts.h` (the cause) and `AudioEngine::DropoutInfo`.
- `preset_mix.rs` ← `core/PresetMix.h`: the shared Hybridize mode, the LCG, Randomize and
  Hybridize over the effect parameters.
- `preset_cycle.rs` ← `core/PresetCycle.h`: FL's preset order, natural comparison, merged
  recursive preset listing, plugin preset folders, ◀ ▶ stepping and the "n / N" hint.
- `detail_chain.rs` ← `core/DetailChain.h`: a track's channel/insert chain, its clips' channels
  and whether an automation target belongs to it.
- `plugin_drop.rs` ← `core/PluginDrop.h`: the drop errors and rules for generator/effect drops on
  Playlist headers and Session tracks, with the small `insertEffectAtRow` subset of
  `core/MixerOps.cpp` it needs.

Once `lynx-core` has these, the modules move there and the UI imports them.

## Ported UI logic

- `art.rs` ← `PluginArt*.inc` + the generator/effect registries: stable art ids (1..229),
  `artForEffect`, `artForInstrument`.
- `skin.rs` ← `PluginSkin.h/.cpp`: accent families, style table/names, plain & default styles,
  forced/override resolution, override string round-trip, pack/unpack, `Ballistics`, hover
  fades, art-layer showing/motion and the style menu's items.
- `skin_title.rs` ← `PluginSkin.cpp`'s title layout: the per-style look, the size a name fits at,
  the narrowest header that shows it whole, and the one-line / "Fruity" above the rest /
  ellipsis decision (measuring and drawing the glyphs are the host's).
- `knob_geometry.rs` ← `PluginSkin.cpp` (Glow) + `PluginStyles.inc` (Neon/Hardware/Vivid):
  the 270° value arc, grown knob cell, and each style's ring/track, cap, pointer, ticks,
  segment ring, lamp ring, skirt/top and knurling teeth, plus the Glow knob's cap shadow,
  machining rings, drag halo, pointer line and hot tip (stroking/colour/glow are host glue).
- `skin_meter.rs` ← `PluginSkin.cpp` (Glow): the LED ladder's gaps, a meter's lit part, glow,
  peak tick and glass, the one-colour meter and the value plate's shadow height (colours and
  stroking are host glue).
- `skin_shapes.rs` ← `PluginSkin.cpp` (Glow): the header's wash spans, glass and accent edge,
  a well's inner shadows and lip, a button's lit spill / sheen or drop shadow, the switch pill's
  knob, the selector's highlight, a section's shadows / sheen / tint spans, a section title's dot,
  text and hairlines, a floating panel's glow and rims, the bottom bar's lines, the brand mark's
  disc and picture, a slider's track / fill / thumb / LED, the power LED and the value plate
  (colours and stroking are host glue).
- `skin_surface.rs` ← `PluginSkin.cpp` (Glow): the canvas's aurora blobs, grain flag, second
  blob's hue shift and vignette, and the bloom sprite's quantised alpha and gradient.
- `thumbs.rs` ← `PluginThumbs.h/.cpp`: picture budget, `fileNameFor` (slug + FNV-1a), shrink
  size / halvings, version folder, `fileFor`, the editor picture's content area / trimming, and
  the demo voice's sample buffer (writing the WAV is host glue).
- `presets.rs` ← `PluginPresetMenu.{h,cpp}`: preset extensions, `.lynxpreset` size/header checks,
  formats, save wildcard, ownership, `PresetStore`, sorted user presets, bar entries, current
  index, stepping, position text and the preset bar's menu structure.
- `picker.rs` ← `PluginPicker.cpp` + `core/PluginCatalog.{h,cpp}` (categories, `select`,
  `vendors`, `countIn`) + `core/PluginPicks.h` (`pushRecent`, `parseRecent`, `formatRecent`,
  `formatRank`, `groupKey`, `groupByFormat`): the picker's entry building (32/64-bit combining,
  hidden filtering, format grouping, built-in VFX entries), left-hand group rows (All,
  Favourites, Recent, Categories, Vendors), search/group filtering, starred builds, recent build
  selection and count text.
- `picker_view.rs` ← `PluginPickerView.cpp` + `core/PickerView.h` + the PluginPicker list columns:
  tile budget, search match and jump, tab order, Ctrl+Backspace, wrapped stepping, FL's row
  packing and the tab font size, the PNG header size, the shown picture size, the
  picture-loading state machine (queue, look again, mark missing, wait, fade-in alpha, readiness,
  when the timer may stop) and the star/list column layout (Bits column collapses off Windows x64).
- `editors.rs` ← `PluginEditors.cpp`: `canOpen(EffectKind)`.
- `drop_ui.rs` ← `PluginDropUi.h`: drop message/title over `plugin_drop::Error` (no mirror now).
- `manager.rs` ← `PluginManager.cpp`: status text, column → sort, counts, filter names, column
  layout, `--snapshot` sample rows and the table's interactions (click / double-click actions,
  the row menu's items and enable rules, the tooltip kinds).
- `preset_container.rs` ← `core/PluginPresets.{h,cpp}`: LYNX's `.lynxpreset` text container
  (header/metadata/base64 payload), safe folder name, VST2 `.fxp/.fxb` big-endian format
  (param/chunk, program/bank) and the preset-audition constants.
- `png.rs` ← the picker's PNG decoder: chunks, zlib/DEFLATE, all five scanline filters, colour
  types 0/2/3/4/6, palette+tRNS, Adam7 interlace, and the picker scaling/brighten helpers.
- `perfmon.rs` ← `core/PluginMonitor.{h,cpp}` (`lynx::perfmon`): sources, smoothed/peak/average
  load per instrument/effect slot, longest-call/spike counters, and FL's search + sort.
- `preset_io.rs`: the preset bar's file I/O through `PresetStore` and `HostedPlugin` (read, header
  and size checks, state save/load, write) over `preset_container`.
- `window.rs` ← `PluginWindow.cpp`: `crashPrompt`, `alwaysSeparateHint`,
  `canAlwaysRunSeparately`, `allPluginParameterTargets`, the wrapper settings pages (tabs, option
  row state, section rows), the Processing menu (buffer options, separate-process choices, MIDI
  input port), `moduleOfPlugin`, `bitsText`, the latency line and the MIDI port combo ids.
- `monitor.rs` ← `PluginMonitorWindow.cpp`: the dropout sentence (over `dropouts::DropoutInfo`),
  millisecond read-outs and load bands.
- `off_panel.rs` ← `PluginsOffPanel.cpp`: row state tag, failure reason, row line, button rules,
  owner names.
- `keys_test.rs` ← `PluginKeysTest.h/.cpp`: the step check and the key-path rules, plus the
  scripted harness (`KeyTestRun`) over a `KeyTestHost`; `FakeKeyTestHost` runs on every platform
  and `windows_host.rs` (cfg(windows)) is the real Win32 posting/subclassing side.
- `off_tag.rs` ← `PluginOffTag.h`: the power sign's geometry.
- `mixer_basics.rs` ← `MixerBasicsCheck.h`: tolerance, rail cap position, wheel fader step.
- `hosts.rs`: the host side of the engine-bound panels behind traits: `PluginsOffHost` +
  `PluginsOffState` (refresh keeping the selection, switch one/all), `MonitorHost` +
  `MonitorState` (plugins-only filter, dropout text) and `HostedPlugin` + `PresetApplier`
  (program/preset entries, ◀ ▶ stepping, Hybridize, file loading through `preset_io`).

## Remaining: host glue / drawing (not ported)

- `PluginSkin` painting (canvas, header, knobs, meters, sections, `ArtLayer`), `PluginStyles.inc`
  and the art themes: JUCE drawing (only the style/art decisions are data here).
- `PluginWindow`: windows, docking, the plugin host, menus, reload flows.
- `PluginPicker` / `PluginPickerView`: building tiles, loading pictures, drag and drop.
- `PluginPresetMenu`: the JUCE menus and applying a preset through the real plugin instance
  (the applier state machine is here, the plugin format behind `HostedPlugin`).
- `PluginThumbs`: capturing/rendering pictures and the background process.
- `PluginManager`: the table component, menus and scan controls.
- `PluginMonitorWindow`: measuring and the table (the core `perfmon` monitor model is ported in
  `perfmon.rs`; `MonitorHost::rows` stands in for the live feed).
- `PluginKeysTest`: the Windows keyboard-hook harness.
- `PluginOffTag.h`, `MixerBasicsCheck.h`: drawing / the JUCE integration harness.
- `MixerComponent.h/.cpp`: the component. Its pure logic is already ported in `lynx-ui-f`
  (`mixer_component.rs`, `mixer_basics_check.rs`) and `lynx-ui-b` (`mix/mixer.rs`), so it is
  skipped here as a duplicate.

## Tests

`cargo test -p lynx-ui-l`: 155 tests (static count). They cover the ported core models (art ids,
preset mix, natural order and merged preset listing, the detail chain, plugin drop), the preset
bar and file I/O, the `.lynxpreset` container and VST2 `.fxp/.fxb` format, the perfmon model, the
PNG decoder and picker scaling, the off-panel controller, the monitor filter, FL's tile packing,
tab font size and list columns, PNG headers and the picture-loading decisions, the manager's table
interactions, the wrapper pages and Processing menu, the dropout sentences, the scripted key-test
run, the header title's fitting and two-line layout, and the Glow/Neon/Hardware/Vivid knob,
meter, header, button, switch, selector, well, slider, power LED, value plate, canvas and bloom
geometry.

No matching `tests/*Tests.inc` covers these helpers directly. The core tests that do exist
(`PluginDrop190hfTests.inc`, `PluginPresets162Tests.inc`, …) target the C++ core and are the
reference for the ported models above; the rest are derived from the C++ implementation's edge
cases as `PORTING.md` asks.
