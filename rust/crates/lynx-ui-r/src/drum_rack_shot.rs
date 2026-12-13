//! Port of `src/ui/DrumRackShot.cpp`: the demo kit's edits, the loop it slices (and its WAV), the pad grid's bounds
//! and hit test, the menus its pictures show, the run orchestration and the hit-test checks it writes to
//! `<prefix>-checks.txt`. Only the final JUCE snapshots and drawing stay with the host, behind [`DrumShotHost`].

/// A rectangle as the C++ `juce::Rectangle<int>` the checks read (`getX`, `getY`, `getCentre`, `isEmpty`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Bounds {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn centre(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The pad view (the geometry of `RackView::padBounds` / `padKeyAt`)

// Mirrors `core/Rack.h` until `lynx-core` ports the Drum Rack API.
pub const DRUM_PAD_COUNT: i32 = 128;
pub const DRUM_PAD_COLUMNS: i32 = 4;
pub const DRUM_PAD_ROWS: i32 = 32;
pub const DRUM_FIRST_PAD: i32 = 36;
pub const DRUM_DEFAULT_SCROLL: i32 = 19;

pub const PAD_OVERVIEW_WIDTH: i32 = 26;
pub const PAD_CELL_MAX: i32 = 50;
pub const PADS_WIDTH: i32 = 6 + PAD_OVERVIEW_WIDTH + 6 + 4 * PAD_CELL_MAX + 6;

/// The pad view's row (from the top) of a key.
pub fn pad_row(key: i32) -> i32 {
    DRUM_PAD_ROWS - 1 - key.clamp(0, DRUM_PAD_COUNT - 1) / DRUM_PAD_COLUMNS
}

/// The first key of a row.
pub fn row_first_key(row: i32) -> i32 {
    (DRUM_PAD_ROWS - 1 - row.clamp(0, DRUM_PAD_ROWS - 1)) * DRUM_PAD_COLUMNS
}

/// The 4 × 4 pad grid inside the pad column, as `RackEditor::place` lays it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadGrid {
    pub overview: Bounds,
    pub grid: Bounds,
    pub scroll: i32,
}

impl PadGrid {
    pub fn new(pads: Bounds, scroll: i32) -> Self {
        if pads.is_empty() {
            return Self { overview: Bounds::default(), grid: Bounds::default(), scroll };
        }
        let mut inner = Bounds::new(pads.x + 6, pads.y + 6, (pads.w - 12).max(0), (pads.h - 12).max(0));
        let overview_w = PAD_OVERVIEW_WIDTH.min(inner.w);
        let overview = Bounds::new(inner.x, inner.y, overview_w, inner.h);
        inner.x += overview_w;
        inner.w -= overview_w;
        let gap = 6.min(inner.w);
        inner.x += gap;
        inner.w -= gap;
        let cell = 12.max(PAD_CELL_MAX.min(inner.w.min(inner.h) / 4));
        let grid = Bounds::new(inner.x, inner.y, cell * 4, cell * 4);
        Self { overview, grid, scroll }
    }

    /// A pad's place in the grid (empty when its row isn't shown).
    pub fn pad_bounds(&self, key: i32) -> Bounds {
        let row = pad_row(key) - self.scroll;
        if row < 0 || row >= 4 || self.grid.is_empty() {
            return Bounds::default();
        }
        let cell = self.grid.w / 4;
        Bounds::new(self.grid.x + (key % DRUM_PAD_COLUMNS) * cell, self.grid.y + row * cell, cell - 3, cell - 3)
    }

    /// The key under a point, or −1.
    pub fn pad_at(&self, p: (i32, i32)) -> i32 {
        for row in self.scroll..self.scroll + 4 {
            if row >= DRUM_PAD_ROWS {
                break;
            }
            for col in 0..DRUM_PAD_COLUMNS {
                let key = row_first_key(row) + col;
                let b = self.pad_bounds(key);
                if p.0 >= b.x && p.0 < b.x + b.w && p.1 >= b.y && p.1 < b.y + b.h {
                    return key;
                }
            }
        }
        -1
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The demo kit

pub const DEMO_PAD_NAMES: [&str; 10] =
    ["Kick", "Snare", "Clap", "Hat Closed", "Tom", "Hat Open", "Rim", "Perc", "Crash", "Ride"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Reverb,
    Delay,
    Compressor,
}

/// A chain slot: a pad chain, or a return chain (after the pad chains).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Chain(i32),
    Return(i32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KitEdit {
    NewDrumRack,
    /// A pad with a one-shot Sampler (`release = 0`).
    AddPad { key: i32, name: &'static str },
    AddReturn(&'static str),
    AddDevice { slot: Slot, effect: Effect },
    SetChoke { chain: i32, group: i32 },
    /// `volume` is the chain-volume slider value (the host applies Live's taper, `rack::volumeGain`).
    SetSend { chain: i32, return_chain: i32, volume: f32 },
    SetAudioTo { chain: i32, target: i32 },
    SelectChain(i32),
    Compile,
}

/// The demo kit of `demoKit()`: ten pads from C1 up, the hats in choke group 1, two return chains, sends, a
/// compressor on the Snare and the Clap playing into the Mix Bus.
pub fn demo_kit_edits() -> Vec<KitEdit> {
    let mut edits = vec![KitEdit::NewDrumRack];
    for (i, name) in DEMO_PAD_NAMES.iter().enumerate() {
        edits.push(KitEdit::AddPad { key: 36 + i as i32, name });
    }
    edits.push(KitEdit::AddReturn("Mix Bus"));
    edits.push(KitEdit::AddReturn("Reverb"));
    edits.push(KitEdit::AddDevice { slot: Slot::Return(0), effect: Effect::Reverb });
    edits.push(KitEdit::AddDevice { slot: Slot::Return(1), effect: Effect::Delay });
    edits.push(KitEdit::SetChoke { chain: 3, group: 1 });
    edits.push(KitEdit::SetChoke { chain: 5, group: 1 });
    edits.push(KitEdit::SetSend { chain: 1, return_chain: 0, volume: 0.6 });
    edits.push(KitEdit::SetSend { chain: 2, return_chain: 0, volume: 0.5 });
    edits.push(KitEdit::SetSend { chain: 7, return_chain: 1, volume: 0.55 });
    edits.push(KitEdit::AddDevice { slot: Slot::Chain(1), effect: Effect::Compressor });
    edits.push(KitEdit::SetAudioTo { chain: 2, target: 0 });
    edits.push(KitEdit::SelectChain(1));
    edits.push(KitEdit::Compile);
    edits
}

// ---------------------------------------------------------------------------------------------------------------
// The loop

pub const LOOP_RATE: u32 = 44100;
const LOOP_SAMPLES: usize = 4 * LOOP_RATE as usize;
const HIT_SPACING: usize = LOOP_RATE as usize / 2;
const HIT_LENGTH: usize = LOOP_RATE as usize * 2 / 5; // 2/5 s

/// JUCE's `Random` (a 32-bit LCG), the sequence the demo loop's noise uses.
struct JuceRandom(u32);

impl JuceRandom {
    fn new(seed: u32) -> Self {
        Self(seed)
    }

    fn next_int(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0
    }

    fn next_float(&mut self) -> f32 {
        (self.next_int() >> 8) as f32 * (1.0 / (1u32 << 24) as f32)
    }
}

/// The loop `writeLoop()` writes: 2 bars at 120 BPM, a hit every half beat, eight hits (the first a falling sine,
/// the others noise of alternating length).
pub fn write_loop_samples() -> Vec<f32> {
    let mut audio = vec![0.0f32; LOOP_SAMPLES];
    let mut random = JuceRandom::new(190);
    for hit in 0..8usize {
        for i in 0..HIT_LENGTH {
            let t = i as f64 / LOOP_RATE as f64;
            let v = if hit % 4 == 0 {
                (2.0 * std::f64::consts::PI * (50.0 + 100.0 * (-t * 30.0).exp()) * t).sin() * (-t * 8.0).exp()
            } else {
                let noise = (random.next_float() * 2.0 - 1.0) as f64;
                noise * (-t * if hit % 2 == 0 { 15.0 } else { 50.0 }).exp()
            };
            audio[hit * HIT_SPACING + i] = (0.8 * v) as f32;
        }
    }
    audio
}

// ---------------------------------------------------------------------------------------------------------------
// WAV writing

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PcmBits {
    Bits16,
    Bits24,
}

impl PcmBits {
    fn bytes(self) -> usize {
        match self {
            Self::Bits16 => 2,
            Self::Bits24 => 3,
        }
    }

    fn bits(self) -> u16 {
        match self {
            Self::Bits16 => 16,
            Self::Bits24 => 24,
        }
    }
}

/// A mono PCM WAV of `samples` (clipped to −1…1), as `WavAudioFormat` writes it.
pub fn wav_pcm(samples: &[f32], rate: u32, bits: PcmBits) -> Vec<u8> {
    let bytes_per_sample = bits.bytes();
    let data_len = samples.len() * bytes_per_sample;
    let mut out = Vec::with_capacity(44 + data_len);
    let put16 = |out: &mut Vec<u8>, v: u16| out.extend_from_slice(&v.to_le_bytes());
    let put32 = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
    out.extend_from_slice(b"RIFF");
    put32(&mut out, 36 + data_len as u32);
    out.extend_from_slice(b"WAVEfmt ");
    put32(&mut out, 16);
    put16(&mut out, 1); // PCM
    put16(&mut out, 1); // mono
    put32(&mut out, rate);
    put32(&mut out, rate * bytes_per_sample as u32);
    put16(&mut out, bytes_per_sample as u16);
    put16(&mut out, bits.bits());
    out.extend_from_slice(b"data");
    put32(&mut out, data_len as u32);
    for &v in samples {
        let v = v.clamp(-1.0, 1.0);
        match bits {
            PcmBits::Bits16 => {
                let s = (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
                out.extend_from_slice(&s.to_le_bytes());
            }
            PcmBits::Bits24 => {
                let s = (v * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                out.extend_from_slice(&s.to_le_bytes()[..3]);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Applying the demo kit through the rack

/// The rack operations `demoKit()` makes. `lynx-core` has the `RackDoc` data but not the Drum Rack API yet, so the
/// host supplies them; a real host forwards to `rack::` in `core/Rack.h`.
pub trait RackHost {
    fn new_drum_rack(&mut self);
    fn add_pad(&mut self, key: i32, name: &str);
    fn add_return(&mut self, name: &str);
    fn add_device(&mut self, slot: Slot, effect: Effect);
    fn set_choke(&mut self, chain: i32, group: i32);
    /// `volume` is the chain-volume slider value; the host applies Live's taper (`rack::volumeGain`).
    fn set_send(&mut self, chain: i32, return_chain: i32, volume: f32);
    fn set_audio_to(&mut self, chain: i32, target: i32);
    fn select_chain(&mut self, chain: i32);
    fn compile(&mut self);
}

/// Applies [`demo_kit_edits`] in order.
pub fn apply_demo_kit(host: &mut impl RackHost) {
    for edit in demo_kit_edits() {
        match edit {
            KitEdit::NewDrumRack => host.new_drum_rack(),
            KitEdit::AddPad { key, name } => host.add_pad(key, name),
            KitEdit::AddReturn(name) => host.add_return(name),
            KitEdit::AddDevice { slot, effect } => host.add_device(slot, effect),
            KitEdit::SetChoke { chain, group } => host.set_choke(chain, group),
            KitEdit::SetSend { chain, return_chain, volume } => host.set_send(chain, return_chain, volume),
            KitEdit::SetAudioTo { chain, target } => host.set_audio_to(chain, target),
            KitEdit::SelectChain(chain) => host.select_chain(chain),
            KitEdit::Compile => host.compile(),
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Menus

pub const SLICE_PER_MENU: [&str; 8] =
    ["Warp Marker", "Transient", "Bar", "1/2 Note", "1/4 Note", "1/8 Note", "1/16 Note", "1/32 Note"];

pub const PAD_MENU_ITEM_COUNT: usize = 12;

/// The items `pad_menu_ok` checks, by index: Live's order, then LYNX's.
pub const PAD_MENU_ORDER: [(usize, &str); 6] = [
    (0, "Rename"),
    (1, "Delete"),
    (3, "Save as Default Pad"),
    (5, "Next Similar"),
    (8, "Return to Reference"),
    (10, "Duplicate"),
];

/// The pad menu in Live's order, then LYNX's: Rename, Delete, …, Save as Default Pad, …, Next Similar, …,
/// Return to Reference, …, Duplicate, Choke.
pub fn pad_menu_ok(items: &[String]) -> bool {
    items.len() == PAD_MENU_ITEM_COUNT && PAD_MENU_ORDER.iter().all(|(i, text)| items[*i].starts_with(text))
}

pub const AUDIO_TO_MENU: [&str; 3] = ["Rack Output", "Drum Rack | a Mix Bus", "Drum Rack | b Reverb"];

pub fn audio_to_menu_ok(items: &[String]) -> bool {
    items == AUDIO_TO_MENU
}

// ---------------------------------------------------------------------------------------------------------------
// The checks run() writes

/// C1 is the bottom-left pad of the default view (PadScrollPosition 19).
pub fn c1_is_bottom_left_pad(c1: Bounds, c1_right: Bounds, c1_below: Bounds, c1_below_minus_one: Bounds) -> bool {
    !c1.is_empty()
        && c1.x <= c1_right.x
        && !c1_below.is_empty()
        && c1_below.y < c1.y
        && c1_below_minus_one.is_empty()
}

pub fn pad_under_centre(pad_key_at_centre: i32, expected: i32) -> bool {
    pad_key_at_centre == expected
}

/// A pad dragged onto another swaps them (Kick on C#1, Snare on C1).
pub fn pads_swapped(name_on_c1: &str, name_on_cs1: &str) -> bool {
    name_on_cs1 == "Kick" && name_on_c1 == "Snare"
}

/// Scrolled to row 0: C1 hidden, G8 (127) shown.
pub fn scrolled_to_top(c1: Bounds, g8: Bounds) -> bool {
    c1.is_empty() && !g8.is_empty()
}

pub fn chain_list_is_wider(width: i32) -> bool {
    width > 900
}

/// A new Drum Rack: pads + devices only.
pub fn empty_rack_opens_as_live(rack_exists: bool, show_pads: bool, show_devices: bool, show_macros: bool, show_chains: bool) -> bool {
    rack_exists && show_pads && show_devices && !show_macros && !show_chains
}

pub fn piano_roll_shown(is_showing: bool, width: i32) -> bool {
    is_showing || width > 0
}

/// Pad names for the key column: 10, C1 = Kick.
pub fn pad_names_ok(names: &[(i32, &str)]) -> bool {
    names.len() == 10 && names.iter().filter(|(key, _)| *key == 36).count() == 1 && names.iter().any(|(key, name)| *key == 36 && *name == "Kick")
}

/// Sliced: a new channel, track and pattern named drums, pads Slice 1…8.
pub fn slice_result_ok(sliced: i32, channel_name: &str, playlist_tracks: usize, track_5_name: &str, pad_36_name: &str) -> bool {
    sliced >= 0 && channel_name == "drums" && playlist_tracks > 5 && track_5_name == "drums" && pad_36_name == "Slice 1"
}

pub const SLICE_PER_TRANSIENT: i32 = 1;
pub const SLICE_PER_QUARTER: i32 = 4;

// ---------------------------------------------------------------------------------------------------------------
// Writing the pictures and the checks

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// An RGBA image: what the host's drawing produces for a snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl RgbaImage {
    pub fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..width * height {
            pixels.extend_from_slice(&rgba);
        }
        Self { width, height, rgba: pixels }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = Vec::with_capacity(4 + data.len());
    crc.extend_from_slice(kind);
    crc.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc).to_be_bytes());
}

/// A PNG of an RGBA image (8-bit, no filter), so the host writes the picture it drew.
pub fn png_rgba(image: &RgbaImage) -> Vec<u8> {
    let (w, h) = (image.width, image.height);
    assert_eq!(image.rgba.len(), (w * h * 4) as usize, "RGBA image size");
    let mut raw = Vec::with_capacity((h * (1 + w * 4)) as usize);
    for y in 0..h {
        raw.push(0); // filter: none
        let at = (y * w * 4) as usize;
        raw.extend_from_slice(&image.rgba[at..at + (w * 4) as usize]);
    }
    let mut zlib = vec![0x78, 0x01];
    if raw.is_empty() {
        zlib.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    } else {
        let mut at = 0;
        while at < raw.len() {
            let n = (raw.len() - at).min(65_535);
            let last = at + n == raw.len();
            zlib.push(u8::from(last));
            zlib.extend_from_slice(&(n as u16).to_le_bytes());
            zlib.extend_from_slice(&(!(n as u16)).to_le_bytes());
            zlib.extend_from_slice(&raw[at..at + n]);
            at += n;
        }
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &zlib);
    png_chunk(&mut out, b"IEND", &[]);
    out
}

/// The files a Drum Rack shot run writes: snapshots (PNG), menus (PNG), texts and sample data.
#[derive(Clone, Debug)]
pub struct ShotFiles {
    pub dir: PathBuf,
}

impl ShotFiles {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        let p = Path::new(name);
        if p.is_absolute() { p.to_path_buf() } else { self.dir.join(p) }
    }

    fn create_parent(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(())
    }

    pub fn write_bytes(&self, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        let path = self.path(name);
        self.create_parent(&path)?;
        fs::write(&path, bytes)?;
        Ok(path)
    }

    pub fn write_text(&self, name: &str, text: &str) -> io::Result<PathBuf> {
        self.write_bytes(name, text.as_bytes())
    }

    pub fn write_png(&self, name: &str, image: &RgbaImage) -> io::Result<PathBuf> {
        self.write_bytes(name, &png_rgba(image))
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The run orchestration

pub type ViewId = u64;

/// A rack view's flags (the `RackDoc` fields `run()` sets before each snapshot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewFlags {
    pub show_macros: bool,
    pub show_pads: bool,
    pub show_chains: bool,
    pub show_devices: bool,
    pub show_io: bool,
    pub show_sends: bool,
    pub show_returns: bool,
    pub pad_scroll: i32,
    pub selected_chain: i32,
}

impl Default for ViewFlags {
    fn default() -> Self {
        Self {
            show_macros: true,
            show_pads: true,
            show_chains: false,
            show_devices: false,
            show_io: false,
            show_sends: false,
            show_returns: false,
            pad_scroll: DRUM_DEFAULT_SCROLL,
            selected_chain: 0,
        }
    }
}

/// A rack snapshot `run` takes: its file name, channel and view flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RackSnapshotPlan {
    pub name: &'static str,
    pub channel: i32,
    pub flags: ViewFlags,
}

/// The rack snapshots of the demo kit (the sliced one depends on the run, so it is not here).
pub const RACK_SNAPSHOTS: [RackSnapshotPlan; 5] = [
    RackSnapshotPlan {
        name: "drumrack-pads",
        channel: 0,
        flags: ViewFlags {
            show_macros: true,
            show_pads: true,
            show_chains: false,
            show_devices: false,
            show_io: false,
            show_sends: false,
            show_returns: false,
            pad_scroll: DRUM_DEFAULT_SCROLL,
            selected_chain: 0,
        },
    },
    RackSnapshotPlan {
        name: "drumrack-pads-scrolled",
        channel: 0,
        flags: ViewFlags {
            show_macros: true,
            show_pads: true,
            show_chains: false,
            show_devices: false,
            show_io: false,
            show_sends: false,
            show_returns: false,
            pad_scroll: 0,
            selected_chain: 0,
        },
    },
    RackSnapshotPlan {
        name: "drumrack-chains-io-sends",
        channel: 0,
        flags: ViewFlags {
            show_macros: false,
            show_pads: true,
            show_chains: true,
            show_devices: true,
            show_io: true,
            show_sends: true,
            show_returns: true,
            pad_scroll: DRUM_DEFAULT_SCROLL,
            selected_chain: 1,
        },
    },
    RackSnapshotPlan {
        name: "drumrack-kit-full",
        channel: 0,
        flags: ViewFlags {
            show_macros: true,
            show_pads: true,
            show_chains: true,
            show_devices: false,
            show_io: true,
            show_sends: true,
            show_returns: true,
            pad_scroll: DRUM_DEFAULT_SCROLL,
            selected_chain: 0,
        },
    },
    RackSnapshotPlan {
        name: "drumrack-chainlist-returns",
        channel: 2,
        flags: ViewFlags {
            show_macros: false,
            show_pads: false,
            show_chains: true,
            show_devices: false,
            show_io: true,
            show_sends: true,
            show_returns: true,
            pad_scroll: DRUM_DEFAULT_SCROLL,
            selected_chain: 0,
        },
    },
];

/// A note the sliced loop replays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SliceNote {
    pub key: i32,
    pub start: i64,
    pub length: i64,
    pub channel: i32,
}

/// What `run()` needs from the host: the app (song edits, views, snapshots, menus) and the rack/slicing calls.
/// Everything here is host glue; the decisions and checks are [`run`]'s.
pub trait DrumShotHost {
    fn begin(&mut self);
    fn dispatch(&mut self);
    fn rack_snapshot(&mut self, channel: i32, flags: ViewFlags) -> ViewId;
    fn channel_view(&mut self, channel: i32) -> ViewId;
    fn set_view_size(&mut self, view: ViewId, width: i32, height: i32);
    fn preferred_width(&self, view: ViewId, height: i32) -> i32;
    fn write_png(&mut self, view: ViewId, name: &str, max_width: Option<i32>);
    fn write_menu_png(&mut self, name: &str, items: &[String]);
    fn write_text(&mut self, name: &str, text: &str);
    fn write_file(&mut self, name: &str, bytes: &[u8]);
    fn pad_bounds(&self, view: ViewId, key: i32) -> Bounds;
    fn pad_key_at(&self, view: ViewId, p: (i32, i32)) -> i32;
    fn drag_pad(&mut self, view: ViewId, from: (i32, i32), to: (i32, i32));
    fn swap_pads(&mut self, channel: i32, from: i32, to: i32);
    fn pad_name(&self, channel: i32, key: i32) -> String;
    fn pad_names(&self, channel: i32) -> Vec<(i32, String)>;
    fn pad_menu(&mut self, view: ViewId, key: i32) -> Vec<String>;
    fn audio_to_menu(&mut self, view: ViewId, track: i32, slot: i32) -> Vec<String>;
    fn rack_flags(&self, channel: i32) -> ViewFlags;
    fn select_channel(&mut self, channel: i32);
    fn show_main(&mut self);
    fn select_tab(&mut self, tab: i32);
    fn piano_roll(&mut self) -> ViewId;
    fn scroll_to_notes(&mut self, view: ViewId);
    fn view_is_showing(&self, view: ViewId) -> bool;
    fn view_width(&self, view: ViewId) -> i32;
    fn view_height(&self, view: ViewId) -> i32;
    fn set_clip_launch_workflow(&mut self, on: bool);
    fn send_change(&mut self);
    fn add_audio_clip(&mut self, sample_path: &str) -> i32;
    fn slice_dialog(&mut self, clip: i32, per: i32) -> ViewId;
    fn grid_slices(&self, file_seconds: f64, from: f32, to: f32, seconds_per_slice: f64) -> Vec<f32>;
    fn slice_to_drum_rack(&mut self, path: &str, slices: &[f32], base_name: &str, end: f32, rack_name: &str) -> i32;
    fn slice_notes(&mut self, slices: &[f32], end: f32, channel: i32) -> Vec<SliceNote>;
    fn add_slice_track(&mut self, clip: i32, drum: i32, notes: &[SliceNote], name: &str) -> i32;
    fn channel_name(&self, channel: i32) -> String;
    fn playlist_track_count(&self) -> usize;
    fn playlist_track_name(&self, index: usize) -> String;
}

fn check(checks: &mut String, what: &str, ok: bool) {
    checks.push_str(if ok { "ok   " } else { "FAIL " });
    checks.push_str(what);
    checks.push('\n');
}

/// `DrumRackShot::run`: the snapshots, menus and checks, in order. Returns the checks text (the host also writes it
/// to `<prefix>-checks.txt`).
pub fn run(host: &mut impl DrumShotHost, prefix: &str) -> String {
    let mut checks = String::new();
    host.begin();
    host.dispatch();

    // 1. the pads with the macros (Live opens a Drum Rack this way)
    let pads_flags = ViewFlags { show_macros: true, show_pads: true, ..ViewFlags::default() };
    let pads = host.rack_snapshot(0, pads_flags);
    host.write_png(pads, &format!("{prefix}-drumrack-pads.png"), None);
    let c1 = host.pad_bounds(pads, DRUM_FIRST_PAD);
    let c1_right = host.pad_bounds(pads, DRUM_FIRST_PAD + 1);
    let c1_below = host.pad_bounds(pads, DRUM_FIRST_PAD + 4);
    let c1_minus = host.pad_bounds(pads, DRUM_FIRST_PAD - 1);
    check(
        &mut checks,
        "C1 is the bottom-left pad of the default view (PadScrollPosition 19)",
        c1_is_bottom_left_pad(c1, c1_right, c1_below, c1_minus),
    );
    check(&mut checks, "the pad under C1's centre is C1", pad_under_centre(host.pad_key_at(pads, c1.centre()), DRUM_FIRST_PAD));

    // a drag of Kick (C1) onto C#1 (Snare): the pads trade places (Live)
    host.drag_pad(pads, c1.centre(), host.pad_bounds(pads, DRUM_FIRST_PAD + 1).centre());
    host.dispatch();
    check(
        &mut checks,
        "a pad dragged onto another swaps them (Kick on C#1, Snare on C1)",
        pads_swapped(&host.pad_name(0, DRUM_FIRST_PAD), &host.pad_name(0, DRUM_FIRST_PAD + 1)),
    );
    host.swap_pads(0, DRUM_FIRST_PAD, DRUM_FIRST_PAD + 1);
    host.dispatch();

    // the overview scrolled to the top rows: C1 no longer shown
    let top = host.rack_snapshot(0, ViewFlags { pad_scroll: 0, ..pads_flags });
    host.write_png(top, &format!("{prefix}-drumrack-pads-scrolled.png"), None);
    check(
        &mut checks,
        "scrolled to row 0: C1 hidden, G8 (127) shown",
        scrolled_to_top(host.pad_bounds(top, DRUM_FIRST_PAD), host.pad_bounds(top, 127)),
    );

    // 2. the chain list with I-O, sends and return chains in Live's column order
    let full_flags = ViewFlags {
        show_macros: false,
        show_pads: true,
        show_chains: true,
        show_devices: true,
        show_io: true,
        show_sends: true,
        show_returns: true,
        pad_scroll: DRUM_DEFAULT_SCROLL,
        selected_chain: 1,
    };
    let full = host.rack_snapshot(0, full_flags);
    host.write_png(full, &format!("{prefix}-drumrack-chains-io-sends.png"), None);
    check(&mut checks, "the chain list view is wider than the pads alone", chain_list_is_wider(host.view_width(full)));
    let kit = host.rack_snapshot(
        0,
        ViewFlags { show_macros: true, show_devices: false, selected_chain: 0, ..full_flags },
    );
    host.write_png(kit, &format!("{prefix}-drumrack-kit-full.png"), None);
    let returns = host.rack_snapshot(
        2,
        ViewFlags { show_macros: false, show_pads: false, show_devices: false, selected_chain: 0, ..full_flags },
    );
    host.write_png(returns, &format!("{prefix}-drumrack-chainlist-returns.png"), None);

    // the pad menu (Live's items, then LYNX's) and the Audio To menu
    let menu_view = host.channel_view(0);
    let pad_menu = host.pad_menu(menu_view, DRUM_FIRST_PAD);
    host.write_menu_png(&format!("{prefix}-drumrack-pad-menu.png"), &pad_menu);
    host.write_text(&format!("{prefix}-drumrack-pad-menu.txt"), &pad_menu.join("\n"));
    check(
        &mut checks,
        "pad menu in Live's order: Rename, Delete, Save as Default Pad, Next Similar … then Duplicate, Choke",
        pad_menu_ok(&pad_menu),
    );
    let audio_to = host.audio_to_menu(menu_view, 2, 3);
    host.write_menu_png(&format!("{prefix}-drumrack-audioto-menu.png"), &audio_to);
    check(
        &mut checks,
        "Audio To: Rack Output, Drum Rack | a Mix Bus, Drum Rack | b Reverb",
        audio_to_menu_ok(&audio_to),
    );

    // 3. a new empty Drum Rack, as it opens
    let empty = host.channel_view(1);
    let width = 420.max(host.preferred_width(empty, 210));
    host.set_view_size(empty, width, 232);
    host.write_png(empty, &format!("{prefix}-drumrack-empty.png"), None);
    let flags = host.rack_flags(1);
    check(
        &mut checks,
        "a new Drum Rack: pads + devices only",
        empty_rack_opens_as_live(true, flags.show_pads, flags.show_devices, flags.show_macros, flags.show_chains),
    );

    // 4. the Piano roll's key column: the pad names on their keys, then the pad rows
    host.select_channel(0);
    host.show_main();
    host.select_tab(1);
    host.dispatch();
    let roll = host.piano_roll();
    host.scroll_to_notes(roll);
    host.dispatch();
    if host.view_width(roll) > 0 && host.view_height(roll) > 0 {
        host.write_png(roll, &format!("{prefix}-pianoroll-padnames.png"), Some(host.view_width(roll).min(520)));
    }
    check(&mut checks, "the Piano roll is shown", piano_roll_shown(host.view_is_showing(roll), host.view_width(roll)));
    let names = host.pad_names(0);
    let names: Vec<(i32, &str)> = names.iter().map(|(k, n)| (*k, n.as_str())).collect();
    check(&mut checks, "pad names for the key column: 10, C1 = Kick", pad_names_ok(&names));
    host.set_clip_launch_workflow(true);
    host.send_change();
    host.dispatch();
    host.scroll_to_notes(roll);
    host.dispatch();
    if host.view_width(roll) > 0 && host.view_height(roll) > 0 {
        host.write_png(roll, &format!("{prefix}-pianoroll-padrows.png"), Some(host.view_width(roll).min(520)));
    }
    host.set_clip_launch_workflow(false);
    host.send_change();

    // 5. Slice to New MIDI Track
    let sample_path = format!("{prefix}-samples/drums.wav");
    host.write_file(&sample_path, &wav_pcm(&write_loop_samples(), LOOP_RATE, PcmBits::Bits16));
    let clip = host.add_audio_clip(&sample_path);
    for (per, name) in [(SLICE_PER_TRANSIENT, "slice-dialog"), (SLICE_PER_QUARTER, "slice-dialog-quarter")] {
        let dialog = host.slice_dialog(clip, per);
        host.write_png(dialog, &format!("{prefix}-{name}.png"), None);
    }
    let per_menu: Vec<String> = SLICE_PER_MENU.iter().map(|s| (*s).to_owned()).collect();
    host.write_menu_png(&format!("{prefix}-slice-per-menu.png"), &per_menu);

    let slices = host.grid_slices(4.0, 0.0, 1.0, 0.5);
    let drum = host.slice_to_drum_rack(&sample_path, &slices, "Slice", 1.0, "drums");
    let notes = host.slice_notes(&slices, 1.0, 0);
    let sliced = host.add_slice_track(clip, drum, &notes, "drums");
    host.dispatch();
    check(
        &mut checks,
        "sliced: a new channel, track and pattern named drums, pads Slice 1…8",
        slice_result_ok(
            sliced,
            &host.channel_name(sliced),
            host.playlist_track_count(),
            &host.playlist_track_name(5),
            &host.pad_name(sliced, DRUM_FIRST_PAD),
        ),
    );
    if sliced >= 0 {
        let v = host.rack_snapshot(
            sliced,
            ViewFlags { show_macros: false, show_pads: true, show_chains: true, show_devices: true, show_io: true, ..ViewFlags::default() },
        );
        host.write_png(v, &format!("{prefix}-slice-result.png"), None);
    }
    host.write_text(&format!("{prefix}-checks.txt"), &checks);
    checks
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn demo_kit_is_the_cpp_demo_kit() {
        let edits = demo_kit_edits();
        assert_eq!(edits[0], KitEdit::NewDrumRack);
        assert_eq!(edits[1], KitEdit::AddPad { key: 36, name: "Kick" });
        assert_eq!(edits[10], KitEdit::AddPad { key: 45, name: "Ride" });
        assert_eq!(edits[11], KitEdit::AddReturn("Mix Bus"));
        assert_eq!(edits[12], KitEdit::AddReturn("Reverb"));
        assert!(edits.contains(&KitEdit::AddDevice { slot: Slot::Return(0), effect: Effect::Reverb }));
        assert!(edits.contains(&KitEdit::AddDevice { slot: Slot::Return(1), effect: Effect::Delay }));
        assert!(edits.contains(&KitEdit::AddDevice { slot: Slot::Chain(1), effect: Effect::Compressor }));
        assert!(edits.contains(&KitEdit::SetSend { chain: 1, return_chain: 0, volume: 0.6 }));
        assert!(edits.contains(&KitEdit::SetSend { chain: 2, return_chain: 0, volume: 0.5 }));
        assert!(edits.contains(&KitEdit::SetSend { chain: 7, return_chain: 1, volume: 0.55 }));
        assert!(edits.contains(&KitEdit::SetChoke { chain: 3, group: 1 }));
        assert!(edits.contains(&KitEdit::SetChoke { chain: 5, group: 1 }));
        assert!(edits.contains(&KitEdit::SetAudioTo { chain: 2, target: 0 }));
        assert_eq!(&edits[edits.len() - 2..], &[KitEdit::SelectChain(1), KitEdit::Compile]);
    }

    #[test]
    fn the_loop_is_2_bars_of_eight_half_beat_hits() {
        let a = write_loop_samples();
        assert_eq!(a.len(), 176_400);
        assert_eq!(a, write_loop_samples()); // deterministic
        assert_eq!(a[0], 0.0); // the sine starts at 0
        assert!(a[HIT_LENGTH] == 0.0); // between the first two hits
        assert!(a[22050..22050 + HIT_LENGTH].iter().any(|v| *v != 0.0));
        assert!(a.iter().all(|v| v.abs() <= 0.8));
    }

    #[test]
    fn menus_are_lives() {
        assert_eq!(SLICE_PER_MENU[0], "Warp Marker");
        assert_eq!(SLICE_PER_MENU[7], "1/32 Note");
        let mut items: Vec<String> = (0..12).map(|i| format!("item {i}")).collect();
        items[0] = "Rename".into();
        items[1] = "Delete".into();
        items[3] = "Save as Default Pad".into();
        items[5] = "Next Similar".into();
        items[8] = "Return to Reference".into();
        items[10] = "Duplicate".into();
        assert!(pad_menu_ok(&items));
        items[10] = "Other".into();
        assert!(!pad_menu_ok(&items));
        assert!(!pad_menu_ok(&items[..11]));
        assert!(audio_to_menu_ok(&AUDIO_TO_MENU.iter().map(|s| s.to_string()).collect::<Vec<_>>()));
        assert!(!audio_to_menu_ok(&["Rack Output".to_owned()]));
    }

    #[test]
    fn the_pad_checks() {
        let c1 = Bounds::new(0, 100, 20, 20);
        assert_eq!(c1.centre(), (10, 110));
        assert!(c1_is_bottom_left_pad(c1, Bounds::new(25, 100, 20, 20), Bounds::new(0, 80, 20, 20), Bounds::default()));
        assert!(!c1_is_bottom_left_pad(Bounds::default(), Bounds::new(25, 100, 20, 20), Bounds::new(0, 80, 20, 20), Bounds::default()));
        assert!(!c1_is_bottom_left_pad(c1, Bounds::new(-1, 100, 20, 20), Bounds::new(0, 80, 20, 20), Bounds::default()));
        assert!(!c1_is_bottom_left_pad(c1, Bounds::new(25, 100, 20, 20), Bounds::default(), Bounds::default()));
        assert!(!c1_is_bottom_left_pad(c1, Bounds::new(25, 100, 20, 20), Bounds::new(0, 120, 20, 20), Bounds::default()));
        assert!(!c1_is_bottom_left_pad(c1, Bounds::new(25, 100, 20, 20), Bounds::new(0, 80, 20, 20), Bounds::new(0, 0, 1, 1)));
        assert!(pad_under_centre(36, 36) && !pad_under_centre(37, 36));
        assert!(pads_swapped("Snare", "Kick") && !pads_swapped("Kick", "Snare"));
        assert!(scrolled_to_top(Bounds::default(), Bounds::new(0, 0, 20, 20)));
        assert!(!scrolled_to_top(Bounds::new(0, 100, 20, 20), Bounds::new(0, 0, 20, 20)));
        assert!(!scrolled_to_top(Bounds::default(), Bounds::default()));
    }

    #[test]
    fn the_view_and_result_checks() {
        assert!(chain_list_is_wider(901) && !chain_list_is_wider(900));
        assert!(empty_rack_opens_as_live(true, true, true, false, false));
        assert!(!empty_rack_opens_as_live(false, true, true, false, false));
        assert!(!empty_rack_opens_as_live(true, true, true, true, false));
        assert!(!empty_rack_opens_as_live(true, true, true, false, true));
        assert!(piano_roll_shown(false, 10) && piano_roll_shown(true, 0) && !piano_roll_shown(false, 0));
        let names = [(36, "Kick"), (37, "Snare"), (38, "Clap"), (39, "X"), (40, "X"), (41, "X"), (42, "X"), (43, "X"), (44, "X"), (45, "X")];
        assert!(pad_names_ok(&names));
        assert!(!pad_names_ok(&names[..9]));
        assert!(!pad_names_ok(&[(36, "Other"); 10]));
        assert!(slice_result_ok(3, "drums", 6, "drums", "Slice 1"));
        assert!(!slice_result_ok(-1, "drums", 6, "drums", "Slice 1"));
        assert!(!slice_result_ok(3, "kit", 6, "drums", "Slice 1"));
        assert!(!slice_result_ok(3, "drums", 5, "drums", "Slice 1"));
        assert!(!slice_result_ok(3, "drums", 6, "kit", "Slice 1"));
        assert!(!slice_result_ok(3, "drums", 6, "drums", "Slice 2"));
    }

    #[test]
    fn pad_grid_matches_rack_editor() {
        assert_eq!(pad_row(36), 22);
        assert_eq!(row_first_key(22), 36);
        assert_eq!(pad_row(127), 0);
        assert_eq!(row_first_key(0), 124);
        assert_eq!(PADS_WIDTH, 244);

        let grid = PadGrid::new(Bounds::new(0, 0, PADS_WIDTH, 232), DRUM_DEFAULT_SCROLL);
        assert_eq!(grid.grid, Bounds::new(38, 6, 200, 200));
        let c1 = grid.pad_bounds(36);
        assert_eq!(c1, Bounds::new(38, 156, 47, 47));
        assert_eq!(grid.pad_bounds(37), Bounds::new(88, 156, 47, 47));
        assert!(grid.pad_bounds(40).y < c1.y);
        assert!(grid.pad_bounds(35).is_empty());
        assert_eq!(grid.pad_at(c1.centre()), 36);
        assert_eq!(grid.pad_at((0, 0)), -1);

        let top = PadGrid::new(Bounds::new(0, 0, PADS_WIDTH, 232), 0);
        assert!(top.pad_bounds(36).is_empty());
        assert!(!top.pad_bounds(127).is_empty());
        assert_eq!(top.pad_at(top.pad_bounds(127).centre()), 127);
    }

    #[test]
    fn wav_bytes_are_pcm() {
        let samples = [0.0f32, 1.0, -1.0, 0.5];
        let b = wav_pcm(&samples, 44100, PcmBits::Bits16);
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), 36 + 8);
        assert_eq!(&b[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(b[16..20].try_into().unwrap()), 16);
        assert_eq!(u16::from_le_bytes(b[20..22].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(b[22..24].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(b[24..28].try_into().unwrap()), 44100);
        assert_eq!(u32::from_le_bytes(b[28..32].try_into().unwrap()), 44100 * 2);
        assert_eq!(u16::from_le_bytes(b[32..34].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(b[34..36].try_into().unwrap()), 16);
        assert_eq!(&b[36..40], b"data");
        assert_eq!(u32::from_le_bytes(b[40..44].try_into().unwrap()), 8);
        let pcm: Vec<i16> = b[44..].chunks_exact(2).map(|c| i16::from_le_bytes(c.try_into().unwrap())).collect();
        assert_eq!(pcm, [0, 32767, -32768, 16384]);
        assert_eq!(b.len(), 52);

        let b24 = wav_pcm(&[1.0, -1.0, 0.5], 48000, PcmBits::Bits24);
        assert_eq!(b24.len(), 44 + 9);
        assert_eq!(u16::from_le_bytes(b24[34..36].try_into().unwrap()), 24);
        assert_eq!(&b24[44..47], &[0xff, 0xff, 0x7f]);
        assert_eq!(&b24[47..50], &[0x00, 0x00, 0x80]);
        assert_eq!(&b24[50..53], &[0x00, 0x00, 0x40]);
    }

    #[derive(Default)]
    struct FakeRack {
        created: bool,
        pads: Vec<(i32, String)>,
        returns: Vec<String>,
        devices: Vec<(Slot, Effect)>,
        choke: Vec<(i32, i32)>,
        sends: Vec<(i32, i32, f32)>,
        audio_to: Vec<(i32, i32)>,
        selected: i32,
        compiled: bool,
        log: Vec<String>,
    }

    impl RackHost for FakeRack {
        fn new_drum_rack(&mut self) {
            self.created = true;
            self.log.push("new".into());
        }
        fn add_pad(&mut self, key: i32, name: &str) {
            self.pads.push((key, name.into()));
            self.log.push(format!("pad {key} {name}"));
        }
        fn add_return(&mut self, name: &str) {
            self.returns.push(name.into());
            self.log.push(format!("return {name}"));
        }
        fn add_device(&mut self, slot: Slot, effect: Effect) {
            self.devices.push((slot, effect));
            self.log.push(format!("device {slot:?} {effect:?}"));
        }
        fn set_choke(&mut self, chain: i32, group: i32) {
            self.choke.push((chain, group));
        }
        fn set_send(&mut self, chain: i32, return_chain: i32, volume: f32) {
            self.sends.push((chain, return_chain, volume));
            self.log.push(format!("send {chain} {return_chain} {volume}"));
        }
        fn set_audio_to(&mut self, chain: i32, target: i32) {
            self.audio_to.push((chain, target));
        }
        fn select_chain(&mut self, chain: i32) {
            self.selected = chain;
        }
        fn compile(&mut self) {
            self.compiled = true;
            self.log.push("compile".into());
        }
    }

    #[test]
    fn the_demo_kit_applies_through_the_rack_host() {
        let mut r = FakeRack::default();
        apply_demo_kit(&mut r);
        assert!(r.created && r.compiled);
        assert_eq!(r.pads.len(), 10);
        assert_eq!(r.pads[0], (36, "Kick".to_owned()));
        assert_eq!(r.pads[9], (45, "Ride".to_owned()));
        assert_eq!(r.returns, vec!["Mix Bus".to_owned(), "Reverb".to_owned()]);
        assert!(r.devices.contains(&(Slot::Return(0), Effect::Reverb)));
        assert!(r.devices.contains(&(Slot::Return(1), Effect::Delay)));
        assert!(r.devices.contains(&(Slot::Chain(1), Effect::Compressor)));
        assert_eq!(r.choke, vec![(3, 1), (5, 1)]);
        assert_eq!(r.sends, vec![(1, 0, 0.6), (2, 0, 0.5), (7, 1, 0.55)]);
        assert_eq!(r.audio_to, [(2, 0)]);
        assert_eq!(r.selected, 1);
        assert_eq!(r.log.first().unwrap(), "new");
        assert_eq!(r.log.last().unwrap(), "compile");
        assert!(r.log.iter().position(|s| s == "send 1 0 0.6").unwrap() < r.log.iter().position(|s| s == "device Chain(1) Compressor").unwrap());
    }

    #[derive(Clone, Copy)]
    struct ViewState {
        scroll: i32,
        width: i32,
        showing: bool,
    }

    struct FakeApp {
        next: ViewId,
        views: HashMap<ViewId, ViewState>,
        pads: HashMap<i32, String>,
        pngs: Vec<String>,
        files: ShotFiles,
        clip_launch: bool,
    }

    impl FakeApp {
        fn new(dir: impl Into<std::path::PathBuf>) -> Self {
            let mut pads = HashMap::new();
            pads.insert(36, "Kick".to_owned());
            pads.insert(37, "Snare".to_owned());
            Self { next: 1, views: HashMap::new(), pads, pngs: Vec::new(), files: ShotFiles::new(dir), clip_launch: false }
        }

        fn view(&mut self, scroll: i32, width: i32) -> ViewId {
            let id = self.next;
            self.next += 1;
            self.views.insert(id, ViewState { scroll, width, showing: true });
            id
        }

        fn grid(&self, view: ViewId) -> PadGrid {
            PadGrid::new(Bounds::new(0, 0, PADS_WIDTH, 232), self.views[&view].scroll)
        }
    }

    impl DrumShotHost for FakeApp {
        fn begin(&mut self) {}
        fn dispatch(&mut self) {}
        fn rack_snapshot(&mut self, _channel: i32, flags: ViewFlags) -> ViewId {
            let width = if flags.show_chains { 1000 } else { PADS_WIDTH };
            self.view(flags.pad_scroll, width)
        }
        fn channel_view(&mut self, _channel: i32) -> ViewId {
            self.view(DRUM_DEFAULT_SCROLL, PADS_WIDTH)
        }
        fn set_view_size(&mut self, view: ViewId, width: i32, _height: i32) {
            self.views.get_mut(&view).unwrap().width = width;
        }
        fn preferred_width(&self, _view: ViewId, _height: i32) -> i32 {
            420
        }
        fn write_png(&mut self, view: ViewId, name: &str, _max_width: Option<i32>) {
            self.pngs.push(name.to_owned());
            let c = (view % 255) as u8;
            self.files.write_png(name, &RgbaImage::solid(2, 2, [c, 0, 0, 255])).unwrap();
        }
        fn write_menu_png(&mut self, name: &str, _items: &[String]) {
            self.pngs.push(name.to_owned());
            self.files.write_png(name, &RgbaImage::solid(2, 2, [0, 0, 0, 255])).unwrap();
        }
        fn write_text(&mut self, name: &str, text: &str) {
            self.files.write_text(name, text).unwrap();
        }
        fn write_file(&mut self, name: &str, bytes: &[u8]) {
            self.files.write_bytes(name, bytes).unwrap();
        }
        fn pad_bounds(&self, view: ViewId, key: i32) -> Bounds {
            self.grid(view).pad_bounds(key)
        }
        fn pad_key_at(&self, view: ViewId, p: (i32, i32)) -> i32 {
            self.grid(view).pad_at(p)
        }
        fn drag_pad(&mut self, view: ViewId, from: (i32, i32), to: (i32, i32)) {
            let grid = self.grid(view);
            let a = grid.pad_at(from);
            let b = grid.pad_at(to);
            if let (Some(x), Some(y)) = (self.pads.remove(&a), self.pads.remove(&b)) {
                self.pads.insert(b, x);
                self.pads.insert(a, y);
            }
        }
        fn swap_pads(&mut self, _channel: i32, from: i32, to: i32) {
            let a = self.pads.remove(&from);
            let b = self.pads.remove(&to);
            if let Some(a) = a {
                self.pads.insert(to, a);
            }
            if let Some(b) = b {
                self.pads.insert(from, b);
            }
        }
        fn pad_name(&self, channel: i32, key: i32) -> String {
            if channel == 3 && key == 36 {
                return "Slice 1".into();
            }
            self.pads.get(&key).cloned().unwrap_or_default()
        }
        fn pad_names(&self, _channel: i32) -> Vec<(i32, String)> {
            (0..10)
                .map(|i| {
                    let key = 36 + i;
                    (key, self.pads.get(&key).cloned().unwrap_or_else(|| format!("Pad {i}")))
                })
                .collect()
        }
        fn pad_menu(&mut self, _view: ViewId, _key: i32) -> Vec<String> {
            ["Rename", "Delete", "Group", "Save as Default Pad", "Color", "Next Similar", "Previous Similar", "X", "Return to Reference", "Y", "Duplicate", "Choke"]
                .iter()
                .map(|s| (*s).to_owned())
                .collect()
        }
        fn audio_to_menu(&mut self, _view: ViewId, _track: i32, _slot: i32) -> Vec<String> {
            AUDIO_TO_MENU.iter().map(|s| (*s).to_owned()).collect()
        }
        fn rack_flags(&self, _channel: i32) -> ViewFlags {
            ViewFlags { show_macros: false, show_pads: true, show_chains: false, show_devices: true, ..ViewFlags::default() }
        }
        fn select_channel(&mut self, _channel: i32) {}
        fn show_main(&mut self) {}
        fn select_tab(&mut self, _tab: i32) {}
        fn piano_roll(&mut self) -> ViewId {
            self.view(DRUM_DEFAULT_SCROLL, 100)
        }
        fn scroll_to_notes(&mut self, _view: ViewId) {}
        fn view_is_showing(&self, view: ViewId) -> bool {
            self.views[&view].showing
        }
        fn view_width(&self, view: ViewId) -> i32 {
            self.views[&view].width
        }
        fn view_height(&self, _view: ViewId) -> i32 {
            232
        }
        fn set_clip_launch_workflow(&mut self, on: bool) {
            self.clip_launch = on;
        }
        fn send_change(&mut self) {}
        fn add_audio_clip(&mut self, _sample_path: &str) -> i32 {
            0
        }
        fn slice_dialog(&mut self, _clip: i32, _per: i32) -> ViewId {
            self.view(DRUM_DEFAULT_SCROLL, 300)
        }
        fn grid_slices(&self, _file_seconds: f64, _from: f32, _to: f32, _seconds_per_slice: f64) -> Vec<f32> {
            vec![0.0, 0.25, 0.5, 0.75]
        }
        fn slice_to_drum_rack(&mut self, _path: &str, _slices: &[f32], _base_name: &str, _end: f32, _rack_name: &str) -> i32 {
            1
        }
        fn slice_notes(&mut self, slices: &[f32], _end: f32, channel: i32) -> Vec<SliceNote> {
            slices
                .iter()
                .enumerate()
                .map(|(i, _)| SliceNote { key: 36 + i as i32, start: i as i64 * 100, length: 100, channel })
                .collect()
        }
        fn add_slice_track(&mut self, _clip: i32, _drum: i32, _notes: &[SliceNote], _name: &str) -> i32 {
            3
        }
        fn channel_name(&self, channel: i32) -> String {
            if channel == 3 { "drums".into() } else { "kit".into() }
        }
        fn playlist_track_count(&self) -> usize {
            6
        }
        fn playlist_track_name(&self, index: usize) -> String {
            if index == 5 { "drums".into() } else { String::new() }
        }
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("lynx-ui-r-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn run_takes_every_picture_and_check() {
        let dir = temp_dir("run");
        let prefix = dir.join("drum").to_string_lossy().into_owned();
        let mut app = FakeApp::new(&dir);
        let checks = run(&mut app, &prefix);
        assert!(!checks.contains("FAIL"), "{checks}");
        assert_eq!(checks.lines().count(), 11);
        assert!(checks.lines().all(|l| l.starts_with("ok")));
        assert_eq!(std::fs::read_to_string(dir.join("drum-checks.txt")).unwrap(), checks);
        assert!(std::fs::read(dir.join("drum-samples/drums.wav")).unwrap().starts_with(b"RIFF"));
        for name in [
            "drumrack-pads.png",
            "drumrack-pads-scrolled.png",
            "drumrack-chains-io-sends.png",
            "drumrack-pad-menu.png",
            "drumrack-audioto-menu.png",
            "drumrack-empty.png",
            "pianoroll-padnames.png",
            "slice-dialog.png",
            "slice-per-menu.png",
            "slice-result.png",
        ] {
            let path = dir.join(format!("drum-{name}"));
            assert!(path.exists(), "{}", path.display());
            let png = std::fs::read(&path).unwrap();
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert!(app.pngs.iter().any(|n| n == &format!("{prefix}-{name}")), "{name}");
        }
        assert!(!app.clip_launch);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn png_is_rgba_with_the_image_size() {
        let png = png_rgba(&RgbaImage::solid(3, 2, [10, 20, 30, 255]));
        assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 3);
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 2);
        assert_eq!(png[24..29], [8, 6, 0, 0, 0]);
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }

    #[test]
    fn rack_snapshot_plans_match_the_run() {
        assert_eq!(RACK_SNAPSHOTS[0].flags.show_macros, true);
        assert_eq!(RACK_SNAPSHOTS[0].flags.show_chains, false);
        assert_eq!(RACK_SNAPSHOTS[1].flags.pad_scroll, 0);
        assert_eq!(RACK_SNAPSHOTS[2].flags.selected_chain, 1);
        assert!(RACK_SNAPSHOTS[2].flags.show_io && RACK_SNAPSHOTS[2].flags.show_sends && RACK_SNAPSHOTS[2].flags.show_returns);
        assert_eq!(RACK_SNAPSHOTS[4].channel, 2);
        assert!(!RACK_SNAPSHOTS[4].flags.show_pads && RACK_SNAPSHOTS[4].flags.show_chains);
    }
}

