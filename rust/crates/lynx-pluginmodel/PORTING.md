# lynx-pluginmodel porting notes

## Ported

- `src/core/RemoteMap.{h,cpp}` -> `src/remotemap.rs` (all functions).
- `src/core/PluginLayout.{h,cpp}` -> `src/pluginlayout.rs`, including the
  `.inc` files it includes (`PluginLayoutFx.inc`, `PluginLayout168r.inc`,
  `PluginLayoutDrums.inc`) and the channel pages it calls from
  `EngineLayouts.cpp` / `PluginLayoutSynths.cpp`.
- State-backed editor controls (`StateParams`) -> `src/pluginlayout_state.rs`
  for all seven tables: Maximus, Fruity Delay Bank, Multiband Delay, EQUO,
  Convolver, Vocodex and Love Philter.
- Effect-state registry -> `src/effectstate.rs`: `state_params(kind)`,
  `state_default(kind)` and `state_value01(kind, raw, index)`. The value reader
  takes either FL's state bytes (`&[u8]`) or already-decoded raw integers
  (`&[i32]`). Every `EffectKind` has an entry; the kinds whose C++ has no state
  parameters have an empty table (the documented identity default).
- `lynx-fx` is a dependency for its EQUO, Multiband Delay and Convolver state
  parsers (their `parse` is reused rather than duplicated); `lynx-core-d` is a
  dependency for its Maximus container parser (`fl_exact::maximusfx::unpack`)
  and Vocodex state parser (`fl_exact::vocodex::parse_state`), the Rust ports
  of the C++ `maximusfx` pack/unpack and `vocodex::parseState`. Checked again:
  none of the four effects has a state parser in `lynx-dsp` / `lynx-dsp-c` /
  `lynx-dsp-e` (`lynx-dsp`'s BlockConvolver is a kernel, `lynx-dsp-e`'s
  fruity_vocoder is the different Fruity Vocoder), and `lynx-ui-j`'s Maximus
  copy cannot be used here because that crate depends on this one. Convolver's
  parser now lives in `lynx-fx` (`convolver_fx::unpack_blob`/`parse_state`,
  the port of C++ `convolver::unpackBlob`/`parseState` with every `State`
  field); the reader here only extracts the knobs/flags `convolverTable`
  reads. Love Philter has no complete document parser anywhere else
  (`lynx-core-d`'s is the lossy engine-conversion view: it drops option
  globals, the shaper-bipolar byte, non-selected patterns and off-LFO
  knobs), so the full `philter::readDoc` port — `Doc` with head, per-unit
  params/`wsBip`, all pattern envelopes with their colour bytes, LFO knobs
  and maps, and the tail — lives in `pluginlayout_state.rs`, including
  `parse()`'s acceptance gate (a version-12 document without the trailing
  byte `parse()` reads is rejected, as in C++). The old Maximus magic check compared a 4-byte slice with the
  5-byte literal `b"LXM X"`, so it rejected every state; the container parser
  now accepts real `LXMX` states (the `stateparams.rs` vector's `LXM ` header
  is rejected by C++ and by the parser alike).
- `StateParams.cpp`'s `Table::with` (writing a control back into the state) ->
  `src/pluginlayout_state.rs`, exposed as `effectstate::state_with` /
  `pluginlayout::state_with` (with `state_read` as the matching `Table::get`):
  Maximus, Multiband Delay, EQUO, Convolver, Vocodex and Love Philter.
  `StateParams.cpp`'s `bankControl` is `pluginlayout::bank_control`.
  Love Philter also gained C++'s `Doc` setters and `writeDoc` (the document is
  re-serialised as stored-block zlib through `lynx-formats`). Fruity Delay
  Bank's write side is in `pluginlayout.rs` (`delay_bank_with`, with the
  `fldbank::parse`/`serialise` pair it needs, version 15 times rescaled).
- Hidden parameters with a panel control (`Effects.h`
  `kHiddenWithControl` / `hiddenEffectParamIndex` / `hiddenEffectParamName`) ->
  `pluginlayout::hidden_param_index` / `hidden_param_name`. Ridge Strip's "32C
  voicing" sits at `mixsuite::ridge::h32` = 92 while the effect info lists 85
  parameters: that gap is C++'s (the fixed `EffectParams` array), not a port
  error, and the C++ `static_assert` ties 92 to the 32C scales that follow.
- `StateParams.cpp`'s `Table::text` (the value as the editor shows it) ->
  `src/pluginlayout_state.rs`, exposed as `effectstate::state_text` /
  `pluginlayout::state_text`: Maximus (with its time / gain / ms helpers),
  Multiband Delay (with `panText`), EQUO, Convolver, Vocodex and Love Philter.
  Fruity Delay Bank's text (`fldbank::controlText` / `globalText`, plus its
  option/global texts) is in `pluginlayout.rs` behind `state_text_in_state`,
  which passes the slot state the C++ text uses as context.
- Unified effect schema -> `src/effectschema.rs`, using
  `lynx-effect-registry`: `effect_schema(kind)` merges the registry's own
  parameters (name, 0..1 range, default) with the state controls, and
  `parameter_by_name` / `EffectSchema::{parameter, state_control}` look names up.
  Repeated names (EQ's two "Mid") return the first, as C++ `paramNamed` does.
- `src/core/BankStates.{h,cpp}` -> `src/bankstates.rs` (the drum / physical
  model preset-bank states and `channelFor`).
- `src/core/EngineLayouts.{h,cpp}` -> `src/enginelayouts.rs`: the named
  public builders (`keplerLayout`, `keplerExoLayout`, `sawerLayout`,
  `transistorBassLayout`, `transistorBassMobileLayout`, `beepMapLayout`,
  `granulizerLayout`, `waspLayout`) that `instrumentLayout` serves and the
  C++ tests call by name. The tables are the captured layout data (see
  below); `transistorBassMobileLayout`'s `erase_if` derivation from the
  desktop page is ported as logic and checked against the captured FLM
  layout. Also fixed here: `synthGroupLayout` serves Harmor (its switch has
  the case) although `synthGroupLayoutKinds` omits it — `pluginlayout::
  synth_group_layout` now matches.

## Audit of the Plugin*/Bank*/Preset*/NativeData*/FlPluginDb* group

Checked across all `lynx-*` crates. Already ported elsewhere, so not duplicated
here:

- BankTrims: `lynx-plugin-c` (`src/bank/trims.rs`)
- PluginMonitor: `lynx-ui-l`, `lynx-ui-m`
- RemotePlugins: `lynx-engine-d`
- PresetCycle, PresetMix: `lynx-ui-l`
- NativeData: `lynx-plugin-d` (and `lynx-plugin-c`)
- FlPluginDb: `lynx-core-d`
- PluginSubstitutes: `lynx-core-e` (`src/plugin_substitutes.rs`)
- PluginPresets: `lynx-core-e`, `lynx-formats-e`

Only BankStates was unclaimed and is ported here.

## How the layout tables were transcribed

The layout tables are data, not logic. Instead of retyping ~3,800 lines of
C++ initialisers by hand, a one-off dumper linked against the already-built
`liblynx_core.a` called the reference `layoutFor`, `instrumentLayout`,
`transistorBassFlmLayout`, `soundgoodizerLayout`, the kind lists, `effectInfo`
and `stateparams::tableFor`, and emitted their exact contents. A generator
turned that dump into `src/pluginlayout_data.rs` (one function per layout so
debug-build stack frames stay small).

The same reference binary produced the state-control test vectors in
`tests/stateparams.rs`: each effect state was built or written through the C++
API, then every control's `get` result was recorded. The Rust parsers are
checked against those 1,889 values.

The dumper and generator are development tools and are not part of this
crate; no C++ is linked or called at build or test time. The generated files
are committed Rust source.

## API notes

- C++ names are ported to Rust snake_case (`layoutFor` -> `layout_for`).
- Overloaded free functions are split by name:
  `midiFires` -> `midi_fires` / `midi_fires_with_global`,
  `usedNumbers` -> `used_numbers` / `used_numbers_with_global`,
  `midiOf` -> `midi_of` / `midi_of_with_prefs`.
- `LayoutItem::type` is `LayoutItem::type_` (`type` is a Rust keyword).
- C++ `const char*` item fields are `Option<&'static str>`, so absent
  (`nullptr`) and present-but-empty are distinct exactly as in C++. The layout
  name lists (`pages`, `menu_switches`, `edited_elsewhere`) never contain null
  in the reference data and stay `Vec<&'static str>`.
- `hostedElsewhere` keeps the C++ mutable-global semantics through
  `hosted_elsewhere()` / `set_hosted_elsewhere(bool)`, backed by a
  `Mutex<bool>` (the C++ inline `bool` is not thread-safe).
- `EffectParams` is a minimal view: `[f32; 192]`. The full type lives with the
  DSP crate.
- `lynx-formats` is a dependency only for its zlib inflater, used by Love
  Philter's document reader.

## Tests

- `tests/remotemap.rs`: mapping, refusals, ranges, rows, global moves, scenes.
- `tests/pluginlayout.rs`: every FL/own layout places its parameters; every
  instrument page exists; all 156 effect layouts are bounded and name real
  parameters; every state-backed control has metadata and a value; options,
  conditions and generated-only mode.
- `tests/stateparams.rs`: six effect states with every control's expected
  value from the C++ reference.
- `tests/state_with.rs`: the write side for Maximus, Multiband Delay, EQUO,
  Convolver, Vocodex and Love Philter, as an FNV-1a hash of every control's
  write, read-back, text and written state against the C++ reference (the
  C++-built states are in `tests/data`), plus the Fruity Delay Bank block.
- `tests/state_sweep.rs`: the full sweep for all seven state-backed effects
  (including Fruity Delay Bank): for every control at its minimum, default,
  maximum and midpoint, text -> with -> get -> text must round-trip, the write
  must be idempotent, and the per-effect FNV-1a hash must equal the C++
  `stateparams::Table` dumper's (recomputed from `liblynx_core.a`).
- `tests/generated_only.rs`: the generated-page switch in isolation.
- `tests/enginelayouts.rs`: `EngineLayouts` adapted from
  `tests/Design168qTests.inc` (`design168q_layouts_name_real_parameters`:
  exact FL name/dimensions, C++ control-count floors, page bounds, parity
  with `instrumentLayout`; the mobile erase and the Wasp placeholder), plus
  `synthGroupLayout(Harmor)` served but unlisted.
- `tests/layout_checksums.rs`: FNV-1a checksums of every effect, instrument and
  special layout against the values computed from the C++ reference dump.
- `tests/state_registry.rs`: one test per `EffectKind` (156 in `lynx-core`
  today), checking every state parameter's range, its default, the default
  round trip through both raw integers and state bytes, and out-of-range
  lookups.
- `tests/effect_schema.rs`: one test per `EffectKind`, checking the schema has
  every registry parameter (same name, range, default) and every state control,
  and that name lookups round-trip.
- `tests/engine_parsers.rs`: the Maximus container and Vocodex state reads
  through the `lynx-core-d` parsers (mix fallback, option clamps, inverted
  Draft, switch bytes, install-data trailer) and the parsers'
  reject-to-default paths.
- Unit tests in `src/pluginlayout_state.rs` for the text side: `panText`, Maximus
  (frequency / slope / time / gain / band fields), and the Multiband Delay, EQUO,
  Convolver, Vocodex and Love Philter value strings. Also: Convolver through
  `lynx-fx`'s parser (every `State` field, version-10 four-knob default,
  embedded WAV, the 0xff path-length escape, every container/FL-state
  prefix truncation rejecting) and the full Love Philter `Doc` (stored-zlib
  synthetic document: option globals, unit params, `wsBip`, waveshaper
  points, non-selected patterns, off-LFO knobs, maps, tail; version-12
  trailing-byte gate, bad-version/truncation rejects).
