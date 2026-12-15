# lynx-core-g porting notes

Port of the `Audio*`, `Wav*`, `Sample*`, `Resampl*`, `Precompute*` model logic of `src/core` that was not
already ported in `lynx-core` or `lynx-engine`. `dsp` engines stay in the dsp crates.

Dependencies: `lynx-core` (the song model), `lynx-engine` (`audio_edit::Document`, `time_stretch::SampleData`),
`lynx-platform` (the ported `SearchQuery` used by the Browser index) and `lynx-dsp` (the complex type the
similarity FFT uses).

## Ported here

| C++ source | Rust module | Notes |
|---|---|---|
| `core/AudioCheck.{h,cpp}` | `audiocheck.rs` | full: `verdict`, `alternatives` (device ranking). No `tests/*Tests.inc` exists; behaviour tests written from the source. |
| `core/WaveAnalysis.{h,cpp}` | `waveanalysis.rs` | full: multi-resolution peak cache, band crossovers, `query`, disk cache (`serialise`/`deserialise`), `bandMix`, `spectralColour`. Tests from `tests/WaveAnalysisTests.inc`. |
| `core/SampleProps.{h,cpp}` | `sampleprops.rs` | full: the arithmetic (`beatsOf`, `tempoOf`, `quickBeats`, `limitTempo`, `roundPitch`, `fromDetectedPitch`, `noteName`, …) and the document side (`formOf`, `toInt16`, `setChannels`, `accept`) on `lynx-engine`'s `audioedit::Document`. Tests from `tests/Gaps190kfNativesTests.inc`. |
| `core/SamplerPage.h` | `samplerpage.rs` | the laws (TIME/MUL/PITCH/Mode list, loop START/END knobs, CROSSFADE, declick names/releases, Content flags, availability predicates, bit depth, sample summary, `removeSample`, `keepOnDiskAvailable`), the waveform menu and view switches and `openInNewChannelName`. Tests from `tests/Sampler190dhTests.inc` (the pure ones) plus menu / naming tests. |
| `core/SamplePrecompute.h` | `sampleprecompute.rs` | full processing chain: declick, ping pong, stereo delay, reverse, legacy chain (pogo / ring / low-pass / fades / boost / clip / EQ), fade stereo, DC, polarity, normalize, crossfade, swap, both legacy reverbs, trim; `needed`, `loopOf`, `playedSpan` (value and cached), `variantKey`, `stretchedFrames`. Tests from `tests/Sampler190dhTests.inc`. |
| `core/WavesApiEq.h` | `wavesapieq.rs` | the generated 550A / 550B / 560 position tables, as raw `[shape, hz, db, q]` rows with `Band` accessors (`api_550a`, `api_550b`, `api_560`, the flat responses, the filter bands). |
| `core/SearchIndex.{h,cpp}` | `searchindex.rs` | full: `isWellFormedUtf8`, `listFolderNames`, `FileSystem`, `FolderListing`, `FolderMatches`, `Index` (`refresh` with dirty folders and rebuild marks, `find`, `folderMatches`, `complete` trees, `adopt`, `sweep`, text file). Tests from `tests/Pr44BrowserListTests.inc` (UTF-8 validation) plus index / refresh / round-trip tests. |
| `core/SampleSimilarity.{h,cpp}` | `similarity.rs` | the model half (`Features` 49, `analyse` with `lynx-dsp`'s complex type in the FFT, `percent`, `Entry`, `Match`, `Index` and its binary file) and the `Service` (the lowest-priority worker pass, the answering thread, index persistence, pause, query priority, cancellation, `waitIdle`). Tests from `tests/Similar190asTests.inc` (analysis, level/silence/rate, index file) plus worker and pause tests. |
| `core/WavetableMatch.inc` (`matchLiveTable`, `liveTableFor`) | `wavetablematch.rs` | the 194 Live table names → LYNX table names, the keyword fallback and the hints. The table registry stays in the dsp crate. |
| `core/DirectWave.{h,cpp}` | `directwave.rs` | DirectWave program/zone reader (model side) and format probe. Has tests. |
| `core/DirectWaveState.{h,cpp}`, `core/DirectWaveZoneDrag.h` | `directwave_state.rs` | Editable DirectWave document (`Doc`/`Node`/`read_doc`/`write_doc`/`fresh_doc`/`set_program`), `.dwp`/`.dwb` file I/O, zone menu actions (`automap`, `remap_as_drumkit`, `copy_to_zones`), `new_zone`, `read_wav_info`, `zone_name_of`, `program_from_sfz`, `drag_zone`. Tests from `tests/DirectWave190hzTests.inc` + drag tests. |
| `core/Sfz.{h,cpp}` (pure parser) | `sfz.rs` | Pure SFZ text parser (`parse`, `note_number`, `Parsed`, `ParsedRegion` with `#define`, `#include`, comments, header inheritance), plus the `scanFile`/`isSfzPath` probe (`scan_file`, `scan_text`, `is_sfz_path`, `ScanInfo`) over a host text reader. Has tests. |
| `core/Sfz.cpp` (`loadText`/`loadFile`/`decodeWavFile`) + `core/SoundFont.h` (`sf::Font`/`Preset`/`Region`/`Envelope`) | `sfzload.rs` | The `sf::Font` conversion: SFZ text → a one-preset font (`Font`/`Preset`/`Region`/`Envelope`/`LoopMode` with the C++ defaults, `Font::find_preset`), sample loading into the mono pool (per-path cache, 8 silent frames per channel block, i16 via `lround(clamp·32767)`), every opcode mapping (key ranges/`key`, velocity, pitch/tune, volume/gain/amplitude attenuation, offset/end, loops from the sample's `smpl` chunk or opcodes, ampeg + `delay`, `amp_veltrack`, lpf `cutoff`/`resonance`, fileg/pitcheg modulation envelope, amplfo/fillfo/pitchlfo, group/off_by/seq/lorand/hirand/trigger/sw_last), `__default_path`/`__note_offset`/`__octave_offset`, key switches on the font, the unknown-opcode count, and the C++ error strings. File access/decoding are host callbacks (`Hooks`: `decode_wav` then the installed `decode`, `path_exists`, `resolve_existing`, `read_include`); `decode_wav_bytes`/`decode_wav_file` are `decodeWavFile` on `lynx-engine`'s WAV reader. Also `FontHandle`/`FontLibrary`/`file_stamp`/`sfz_font_loader` (`loadFontFile`'s background cache: one load per path+stamp, weak cache, listener fired after each load, `get_now` waits on a hit) with the loader/stamp as host callbacks. Tests from `tests/Issues167oTests.inc` (the model half; playback is the SoundFont voice engine). |
| `core/GrooveAudio.h` | `grooveaudio.rs` | full: `Hit`, `contentBeat`, `hitsOf` (attacks via `lynx-engine`'s `detect_attacks`, the clipwarp mono mix repeated — see the module note), `extract` (over `lynx-core`'s `groove::extract`) and `commit` (shared-channel copy, warp markers at the grooved beats, slot groove cleared; the `WarpEdit` marker arithmetic is repeated locally as in `lynx-ui-b`/`lynx-engine-g`). Tests from `tests/Groove190fmTests.inc`/the 190kc `Main.cpp` groove-on-audio-clip check plus guard tests. |
| `core/GigFile.{h,cpp}` | `gigfile.rs` | GIG reader (model side) and format probe. Has tests. |
| `core/KontaktFile.{h,cpp}` | `kontaktfile.rs` | Kontakt/NKI reader (model side) and format probe. Has tests. |
| (NCW probe) | `ncw.rs` | NCW header probe used by `samplerimport` (`is_ncw`); full NCW decode stays in `lynx-formats-d`/`lynx-engine-host`. |
| `core/SoundFontProgram.{h,cpp}` | `soundfont_program.rs` | SoundFont program/zone reader (model side). Has tests. |
| `core/SoundFontIndex.{h,cpp}` + `category`/`categories` of `SoundFont.cpp` | `soundfont_index.rs` | the preset search index: `findFontFiles` (recursive, sorted, depth and entry limits), `searchFonts` (word/prefix/substring ranking, stable ties), `IndexedFont`/`SearchHit`, the cache text (`toText`/`fromText`), the General MIDI `category`, and `PresetIndex` (cache load/save, background scan that reuses unchanged fonts, `addFont`, `search`, `presetCount`, `busy`, `generation`). Tests from `tests/SoundFont158Tests.inc` (the preset search index and category checks) plus text/scan tests. |
| `core/SamplerImport.{h,cpp}` | `samplerimport.rs` | sampler import/probing wired to the ported readers (DirectWave/GIG/Kontakt/SoundFont/NCW) and `lynx-formats` FLP import. Has tests. |
| `core/WaveTraveller.{h,cpp}` | `wavetraveller.rs` | model/state side: `Patch`/`State`/`Point`, knob↔value mapping, spline table build, state parse/write, preset apply. Voice engine/rendering is not model logic. Has tests. |
| `core/WavetableSynth.h` (param/layout) + `WavetableUser.cpp` (user-data model) | `wavetable.rs` | model side: param indices/layout/defaults, warp/LFO/math helpers, user-table/sample/spectral data model, user-data encode/decode, `apply_to_channel`. Engine voices/mipmap rendering/import DSL stay in the dsp/instrument layer. Has tests. |
| `core/AutoSampler.{h,cpp}` | `autosampler.rs` | full pure part: `Options`/`clamped`, `plan`/`renderSeconds`, `makeRenderSong`, `cutTakes` (silence stop, hold+max, declick, mono modes, one-gain normalize), `zones`, `makeSamplerChannel`, `takeFileName`. `float32`/`masterEffects` stay caller/export options, as in the C++. Tests from `tests/Rack165Tests.inc` (`rack165_autosampler_*`) plus clamp/edge tests. |
| `core/SoundLibrary.{h,cpp}` | `soundlib.rs` | full: `Category`/`categoryName`, `categoryFor`, `builtIn`, `fromFonts`, `pluginCategory`, `fromPlugins`, `filter`, `channelFor`, `withSound`, `sameSound`, `find`, `step`, `auditionKeys`. Synth presets and preset-cycle from `lynx-plugin-d`, bank registry from `lynx-platform`, SoundFont defaults from `lynx-core-i` (new deps of this crate); engine names are `natives::instrumentEngines()`'s, tabulated here as in the C++. `builtIn` rebuilds per call (the C++ builds once; the Rust bank registry is run-time) and does not skip a bank preset with no `apply` (the Rust registry always carries one). Tests from `tests/SimpleFx190buTests.inc` (`simplefx190bu_sound_library`, minus the audio-render audition) and `tests/SimpleGate190dgTests.inc` (`simple190dg_sound_library_plugins`). |

`cargo test -p lynx-core-g`: 210 passed, 0 failed.

Notes on fidelity:

- `SampleData.crop_from` / `crop_to` are `i64` frame indices in `lynx-engine` while the C++ kept fractions of the
  file. `sampleprecompute` now works the fractions out exactly as the C++ (`crop_frame` / `crop_fraction`) and only
  converts at the `SampleData` boundary; `played_span` converts back before applying the C++ formula.
- `openInNewChannelName` needs `core/CopyName.h`. The same port exists in `lynx-ui-h/src/copy_name.rs`, but that
  crate does not export it (its `lib.rs` declares no module), and this crate may not edit it, so the two small
  helpers are repeated here with a comment. To share it, `lynx-ui-h` needs `pub mod copy_name;` in its `lib.rs` (or
  `copy_name` moved to a crate both depend on).
- `SampleSimilarity::Service`'s callbacks are `Send + Sync` trait objects (it crosses two threads), where
  `SearchIndex`'s `FileSystem` stays single-threaded.
- The OS thread-priority lowering of the worker (`setpriority` / `SetThreadPriority` / QoS) is left to the host: it
  is a scheduling hint, not behaviour.
- `soundfont_index` stores its cache text unsealed. The C++ seals it with `core/CacheCheck.h`; that module is ported
  in `lynx-formats-d`, which this crate does not depend on. The index text and its parsing are the same.
- The crate did not compile at the start of this batch (edition-2024 `gen` keyword, missing lifetimes, `?` in a
  `String` function, an unresolved `lynx_codecs`, integer type mixes, a closure that needed `Fn`). Those are fixed in
  the crate itself. Several existing tests also expected values the C++ does not produce (table length 1024 vs 1022,
  FastLZ copy length, a preset record wrapped in another chunk, a sample folder that shadows the shared-data one);
  they now assert the C++ behaviour.

## Skipped: already ported elsewhere

| C++ source | Existing port |
|---|---|
| `AudioCapture.h` | `lynx-engine/src/audio_capture.rs` |
| `AudioEdit.{h,cpp}`, `AudioEditTools`, `AudioToMidi` | `lynx-engine/src/audio_edit.rs`, `audio_edit_tools.rs`, `audio_to_midi.rs` |
| `SampleFiles.h` | `lynx-core/src/samplefiles.rs` |
| `SampleAnalysis.{h,cpp}` (pure helpers) | `lynx-platform/src/sample_analysis.rs` |
| `SamplePrecompute.h` (the effect flags) | `lynx-core/src/song/values.rs` (`SamplePrecompute`), stretching in `lynx-engine/src/time_stretch.rs` |
| `WavPack.{h,cpp}` | `lynx-codecs-c` (WavPack stream/header/entropy/decorrelation) |
| `SearchQuery.{h,cpp}` | `lynx-platform/src/search_query.rs` |

## Not ported here (out of scope / engine, not model logic)

- `WavetableSynth.cpp` / `WavetableTables.cpp` / `WavetableUser.cpp` engine parts: Helix voices, mipmapped
  tables, import and expression language - dsp/instrument engine. Model/param/user-data parts are in `wavetable.rs`;
  Live-name mapping is in `wavetablematch.rs`.
- `WaveTraveller.cpp` voice engine (spline/interpolation render, sinc export, envelopes) - dsp/instrument engine.
  Model/state/table-build/serialization is in `wavetraveller.rs`.
- `Resampl*`: no such files in `src/core`.

No stubs or `todo!()`.
