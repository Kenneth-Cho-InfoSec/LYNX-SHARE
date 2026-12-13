//! Port of `src/core/WarpModes.h`.
//!
//! The warp mode's own settings in the Clip View: Beats' Preserve chooser, Transient Loop Mode and Transient Envelope,
//! Tones' and Texture's Grain Size. The values are the channel's `SamplerSettings::warp_modes`, rendered offline by
//! `TimeStretch`. The warp mode stays on the channel; an edit from one grid clip's Clip View first gives that clip its
//! own copy of the channel when other clips play it too (like "Make unique").

use lynx_core::song::{ClipKind, SamplerSettings, Song, StretchMethod, WarpModeSettings};

// `copyname::next` from core/CopyName.h: "<base> #n", n counting on from the number `name` already ends in.
fn copy_number(name: &str, base: &mut String) -> i32 {
    *base = name.to_string();
    let Some(hash) = name.rfind(" #") else {
        return 0;
    };
    if hash == 0 {
        return 0;
    }
    let digits = &name[hash + 2..];
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return 0;
    }
    let n: i32 = digits.parse().unwrap_or(0);
    if n < 1 {
        return 0;
    }
    *base = name[..hash].to_string();
    n
}

fn next_copy_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut base = String::new();
    let mut n = copy_number(name, &mut base).max(1) + 1;
    loop {
        let made = format!("{base} #{n}");
        if !taken(&made) {
            return made;
        }
        n += 1;
    }
}

/// Beats › Preserve, index = `beats_preserve` (0…5 the note grid, 6 Transients).
pub fn preserve_names() -> &'static [&'static str; 7] {
    &["1 Bar", "1/2", "1/4", "1/8", "1/16", "1/32", "Transients"]
}
/// Beats › Transient Loop Mode, index = `beats_loop`.
pub fn loop_names() -> &'static [&'static str; 3] {
    &["Loop Off", "Loop Forward", "Loop Back-and-Forth"]
}

/// The .lynx form of a channel's warpModes: the struct's numbers in its order.
pub fn to_list(w: &WarpModeSettings) -> [f64; 11] {
    [
        w.beats_preserve as f64,
        w.beats_loop as f64,
        w.beats_envelope as f64,
        w.tones_grain as f64,
        w.texture_grain as f64,
        w.texture_flux as f64,
        w.pro_formants as f64,
        w.pro_envelope as f64,
        if w.complex_pro { 1.0 } else { 0.0 },
        w.beats_law as f64,
        w.warp_law as f64,
    ]
}

/// fromList clamps to the ranges LYNX keeps; fewer than nine numbers: defaults.
pub fn from_list(m: &[f64]) -> WarpModeSettings {
    let mut w = WarpModeSettings::default();
    if m.len() < 9 {
        return w;
    }
    let at = |k: usize| m[k];
    w.beats_preserve = (at(0) as i32).clamp(0, WarpModeSettings::PRESERVE_TRANSIENTS) as u8;
    w.beats_loop = (at(1) as i32).clamp(0, 2) as u8;
    w.beats_envelope = at(2).clamp(0.0, 100.0) as f32;
    w.tones_grain = at(3).clamp(WarpModeSettings::TONES_GRAIN_MIN, WarpModeSettings::TONES_GRAIN_MAX) as f32;
    w.texture_grain = at(4).clamp(WarpModeSettings::TEXTURE_GRAIN_MIN, WarpModeSettings::TEXTURE_GRAIN_MAX) as f32;
    w.texture_flux = at(5).clamp(0.0, 100.0) as f32;
    w.pro_formants = at(6).clamp(0.0, 100.0) as f32;
    w.pro_envelope = at(7).clamp(8.0, 256.0) as f32;
    w.complex_pro = at(8) != 0.0;
    w.beats_law = if m.len() >= 10 && at(9) >= 1.5 {
        WarpModeSettings::BEATS_LAW_PITCH_AWARE
    } else if m.len() >= 10 && at(9) >= 0.5 {
        WarpModeSettings::BEATS_LAW_MEASURED
    } else {
        WarpModeSettings::BEATS_LAW_CLASSIC
    };
    w.warp_law = if m.len() >= 11 && at(10) >= 0.5 { WarpModeSettings::WARP_LAW_MEASURED } else { WarpModeSettings::WARP_LAW_CLASSIC };
    w
}

/// How many clips (the Playlist's and the clip grid's) play audio channel `channel`.
pub fn clips_of_channel(song: &Song, channel: i32) -> i32 {
    let mut n = 0;
    for c in song.playlist.iter() {
        n += if c.kind == ClipKind::Audio && c.channel == channel { 1 } else { 0 };
    }
    if let Some(grid) = &song.clip_grid {
        for c in &grid.clips {
            n += if c.kind == ClipKind::Audio && c.channel == channel { 1 } else { 0 };
        }
    }
    n
}

/// The audio clip of the clip grid in (track, scene), as its index.
pub fn grid_audio_clip(song: &Song, track: i32, scene: i32) -> Option<usize> {
    let grid = song.clip_grid.as_ref()?;
    grid.clips.iter().position(|c| {
        c.track == track
            && c.kind == ClipKind::Audio
            && c.grid_slot >= 0
            && (c.grid_slot as usize) < grid.slots.len()
            && grid.slots[c.grid_slot as usize].scene == scene
    })
}

/// The channel an edit of the grid clip in (track, scene) changes. When other clips play its channel too, the clip
/// moves to a copy of it named "<name> #2" (the first free number, as Make unique) and that copy is returned.
/// -1: no audio clip there.
pub fn own_channel_for_grid_clip(song: &mut Song, track: i32, scene: i32) -> i32 {
    let Some(clip_index) = grid_audio_clip(song, track, scene) else {
        return -1;
    };
    let source = song.clip_grid.as_ref().unwrap().clips[clip_index].channel;
    if source < 0 || source as usize >= song.channels.size() {
        return -1;
    }
    if clips_of_channel(song, source) <= 1 {
        return source;
    }
    let mut copy = song.channels[source as usize].clone();
    copy.name = next_copy_name(&copy.name, |name| song.channels.iter().any(|c| c.name == name));
    song.channels.push(copy);
    let channel = song.channels.size() as i32 - 1;
    song.clip_grid.as_mut().unwrap().clips[clip_index].channel = channel;
    channel
}

fn stretch_method_from(i: i32) -> StretchMethod {
    match i {
        1 => StretchMethod::Transients,
        2 => StretchMethod::Mono,
        3 => StretchMethod::Beats,
        4 => StretchMethod::Tones,
        5 => StretchMethod::Texture,
        6 => StretchMethod::Complex,
        _ => StretchMethod::General,
    }
}

/// The warp mode of channel `channel`: `method` = a StretchMethod index, or −1 for Re-Pitch (speed and pitch together).
pub fn set_mode(song: &mut Song, channel: i32, method: i32) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    let s = &mut song.channels[channel as usize].sampler;
    s.keep_pitch = method >= 0;
    if method >= 0 {
        s.stretch_method = stretch_method_from(method.clamp(0, 6));
    }
    s.warp_modes.complex_pro = false; // (a mode chosen in LYNX is LYNX's own Complex, not an imported Complex Pro)
    s.move_baked_pitch_to_knob(); // (a Complex Pro transposition goes to the Pitch knob outside it)
    true
}

/// The settings shown for each mode, clamped to the ranges LYNX keeps.
pub fn set_preserve(song: &mut Song, channel: i32, index: i32) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    song.channels[channel as usize].sampler.warp_modes.beats_preserve =
        index.clamp(0, WarpModeSettings::PRESERVE_TRANSIENTS) as u8;
    true
}
pub fn set_loop_mode(song: &mut Song, channel: i32, index: i32) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    song.channels[channel as usize].sampler.warp_modes.beats_loop = index.clamp(0, 2) as u8;
    true
}
pub fn set_envelope(song: &mut Song, channel: i32, value: f64) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    song.channels[channel as usize].sampler.warp_modes.beats_envelope = value.clamp(0.0, 100.0) as f32;
    true
}
/// Tones' or Texture's Grain Size (the one of the channel's current mode), in Live's ranges.
pub fn set_grain(song: &mut Song, channel: i32, value: f64) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    let s = &mut song.channels[channel as usize].sampler;
    if s.stretch_method == StretchMethod::Tones {
        s.warp_modes.tones_grain = value.clamp(WarpModeSettings::TONES_GRAIN_MIN, WarpModeSettings::TONES_GRAIN_MAX) as f32;
    } else if s.stretch_method == StretchMethod::Texture {
        s.warp_modes.texture_grain = value.clamp(WarpModeSettings::TEXTURE_GRAIN_MIN, WarpModeSettings::TEXTURE_GRAIN_MAX) as f32;
    } else {
        return false;
    }
    true
}
/// Texture's Flux and Complex Pro's Formants / Envelope are shown only when LYNX's engine plays them.
pub fn texture_flux_plays(w: &WarpModeSettings) -> bool {
    w.warp_law >= WarpModeSettings::WARP_LAW_MEASURED
}
pub fn complex_pro_plays(w: &WarpModeSettings) -> bool {
    w.warp_law >= WarpModeSettings::WARP_LAW_MEASURED
}
/// Whether a clip transposition of this channel is rendered offline with its warp mode.
pub fn pro_transposes(s: &SamplerSettings) -> bool {
    s.keep_pitch && s.bakes_pitch() && s.stretch_method != StretchMethod::Beats
}

/// The grid clip in (track, scene) transposed by `semitones`: on a Complex Pro or Texture channel the channel's
/// offline transposition, else the clip's real-time pitch. `channel` must already be the clip's own.
pub fn set_clip_transpose(song: &mut Song, channel: i32, track: i32, scene: i32, semitones: f32) -> bool {
    let Some(clip_index) = grid_audio_clip(song, track, scene) else {
        return false;
    };
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    let pro = pro_transposes(&song.channels[channel as usize].sampler);
    if pro {
        song.channels[channel as usize].sampler.stretch_pitch = semitones.clamp(-48.0, 48.0);
        song.clip_grid.as_mut().unwrap().clips[clip_index].pitch = 0.0;
    } else {
        song.clip_grid.as_mut().unwrap().clips[clip_index].pitch = semitones.clamp(-12.0, 12.0);
    }
    true
}
/// The Texture / Complex Pro law: Classic or Measured.
pub fn set_warp_law(song: &mut Song, channel: i32, law: i32) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    let s = &mut song.channels[channel as usize].sampler;
    s.warp_modes.warp_law = if law != 0 { WarpModeSettings::WARP_LAW_MEASURED } else { WarpModeSettings::WARP_LAW_CLASSIC };
    s.move_baked_pitch_to_knob();
    true
}
pub fn set_flux(song: &mut Song, channel: i32, value: f64) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    song.channels[channel as usize].sampler.warp_modes.texture_flux = value.clamp(0.0, 100.0) as f32;
    true
}
pub fn set_pro_formants(song: &mut Song, channel: i32, value: f64) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    song.channels[channel as usize].sampler.warp_modes.pro_formants = value.clamp(0.0, 100.0) as f32;
    true
}
pub fn set_pro_envelope(song: &mut Song, channel: i32, value: f64) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    song.channels[channel as usize].sampler.warp_modes.pro_envelope = value.clamp(8.0, 256.0) as f32;
    true
}
/// Beats' law: Classic, Measured or PitchAware.
pub fn set_beats_law(song: &mut Song, channel: i32, law: i32) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    song.channels[channel as usize].sampler.warp_modes.beats_law = if law >= 2 {
        WarpModeSettings::BEATS_LAW_PITCH_AWARE
    } else if law != 0 {
        WarpModeSettings::BEATS_LAW_MEASURED
    } else {
        WarpModeSettings::BEATS_LAW_CLASSIC
    };
    true
}
/// Live's Complex Pro: LYNX's Complex with the clip's formants kept.
pub fn set_complex_pro(song: &mut Song, channel: i32) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    let s = &mut song.channels[channel as usize].sampler;
    s.keep_pitch = true;
    s.stretch_method = StretchMethod::Complex;
    s.warp_modes.complex_pro = true;
    true
}
