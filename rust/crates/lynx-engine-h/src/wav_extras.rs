//! FL's extra data in exported WAV files. Port of the WAV extras of `src/core/ExportOptions.cpp`
//! (REA_rodada167l §3): the smpl / acid / cue / LIST adtl / tlst chunks and appending them to a file.

use std::fs;
use std::path::Path;

use lynx_core::song::marker::Marker;
use lynx_core::song::meter::meter_unit;
use lynx_core::song::song::Song;

use crate::export_options::{Options, Range};
use crate::export_song::{has_selection, make_render_song};

#[derive(Clone, Debug, PartialEq)]
pub struct WavExtras {
    /// smpl: one loop over the music
    pub loop_region: bool,
    /// The music's length (no tail): the loop is [0, music_frames - 1]
    pub music_frames: i64,
    /// acid: tempo information
    pub acid: bool,
    pub tempo: f32,
    pub numerator: i32,
    pub denominator: i32,
    pub markers: Vec<Cue>,
}

impl Default for WavExtras {
    fn default() -> Self {
        Self { loop_region: false, music_frames: 0, acid: false, tempo: 120.0, numerator: 4, denominator: 4, markers: Vec::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cue {
    pub frame: i64,
    /// empty: FL's "Marker <index>"
    pub name: String,
}

fn put32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn put16(b: &mut Vec<u8>, v: u16) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn put_tag(b: &mut Vec<u8>, tag: &[u8; 4]) {
    b.extend_from_slice(tag);
}
fn put_float(b: &mut Vec<u8>, f: f32) {
    put32(b, f.to_bits());
}
/// A chunk: tag, size, body, pad byte.
fn chunk(out: &mut Vec<u8>, tag: &[u8; 4], body: &[u8]) {
    put_tag(out, tag);
    put32(out, body.len() as u32);
    out.extend_from_slice(body);
    if body.len() % 2 != 0 {
        out.push(0);
    }
}

/// What `o` asks for, for the export of `song` at `sample_rate`.
pub fn wav_extras(song: &Song, o: &Options, sample_rate: f64) -> WavExtras {
    let mut x = WavExtras::default();
    let (copy, music_ticks, loop_ticks) = make_render_song(song, o, 0);
    x.music_frames = (copy.seconds_for_ticks(music_ticks) * sample_rate).round() as i64;
    x.loop_region = o.loop_markers;
    x.acid = o.save_tempo;
    x.tempo = song.bpm as f32;
    x.numerator = song.beats_per_bar.max(1);
    x.denominator = meter_unit(song.beat_unit);
    if o.playlist_markers {
        let selection = o.range == Range::Selection && has_selection(song);
        let start = if selection { song.loop_start } else { 0 };
        let end = if selection { song.loop_end } else { start + loop_ticks };
        let start_seconds = song.seconds_for_ticks(start);
        for m in song.markers_ref() {
            if m.action == Marker::NONE && !m.is_signature() && m.tick >= start && m.tick < end {
                x.markers.push(Cue {
                    frame: ((song.seconds_for_ticks(m.tick) - start_seconds) * sample_rate).round() as i64,
                    name: m.name.clone(),
                });
            }
        }
        x.markers.sort_by_key(|c| c.frame); // stable
    }
    x
}

/// The chunks FL writes after "data": smpl, acid, cue, LIST adtl (labl), tlst.
pub fn wav_extra_chunks(x: &WavExtras, sample_rate: f64, data_frames: i64) -> Vec<u8> {
    let mut out = Vec::new();
    if x.loop_region {
        let mut b = Vec::new();
        put32(&mut b, 0);
        put32(&mut b, 0);
        put32(&mut b, (1.0e9 / sample_rate.max(1.0)).round() as u32);
        put32(&mut b, 60);
        put32(&mut b, 0);
        put32(&mut b, 0);
        put32(&mut b, 0);
        put32(&mut b, 1);
        put32(&mut b, 0);
        put32(&mut b, 0x20000);
        put32(&mut b, 0x400);
        put32(&mut b, 0);
        put32(&mut b, (x.music_frames - 1).max(0) as u32);
        put32(&mut b, 0);
        put32(&mut b, 0);
        chunk(&mut out, b"smpl", &b);
    }
    if x.acid {
        let mut b = Vec::new();
        put32(&mut b, 4);
        put16(&mut b, 60);
        put16(&mut b, 0x80);
        put_float(&mut b, 0.0);
        put32(&mut b, (data_frames as f64 * x.tempo as f64 / (sample_rate.max(1.0) * 60.0)).round() as u32);
        put16(&mut b, x.numerator as u16);
        put16(&mut b, x.denominator as u16);
        put_float(&mut b, x.tempo);
        chunk(&mut out, b"acid", &b);
    }
    if !x.markers.is_empty() {
        let mut cue = Vec::new();
        let mut adtl = Vec::new();
        let mut tlst = Vec::new();
        put32(&mut cue, x.markers.len() as u32);
        put_tag(&mut adtl, b"adtl");
        for (i, marker) in x.markers.iter().enumerate() {
            let id = 0x10000u32 + i as u32;
            let frame = marker.frame.max(0) as u32;
            put32(&mut cue, id);
            put32(&mut cue, frame);
            put_tag(&mut cue, b"data");
            put32(&mut cue, 0);
            put32(&mut cue, 0);
            put32(&mut cue, frame);
            let name = if marker.name.is_empty() { format!("Marker {i}") } else { marker.name.clone() };
            let mut l = Vec::new();
            put32(&mut l, id);
            l.extend_from_slice(name.as_bytes());
            l.push(0);
            chunk(&mut adtl, b"labl", &l);
        }
        chunk(&mut out, b"cue ", &cue);
        chunk(&mut out, b"LIST", &adtl);
        if x.markers.len() < 0x7e {
            put32(&mut tlst, x.markers.len() as u32);
            for i in 0..x.markers.len() {
                put_tag(&mut tlst, b"cue ");
                put32(&mut tlst, (0x10000u32 + i as u32).wrapping_sub(1));
                put32(&mut tlst, 1);
                tlst.push(0xff);
                tlst.push((0x3c + i).min(0x83) as u8);
                tlst.push(0x90);
                tlst.push(0);
                put32(&mut tlst, 0);
                put32(&mut tlst, 0);
            }
            chunk(&mut out, b"tlst", &tlst);
        }
    }
    out
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Appends `chunks` to the RIFF/WAVE file at `path` and fixes the RIFF size.
pub fn append_wav_chunks(path: &Path, chunks: &[u8]) -> bool {
    if chunks.is_empty() {
        return true;
    }
    let Ok(mut data) = fs::read(path) else { return false };
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return false;
    }
    if data.len() % 2 != 0 {
        data.push(0);
    }
    data.extend_from_slice(chunks);
    if (data.len() as u64).saturating_sub(8) > 0xffff_ffff {
        return false;
    }
    let size = (data.len() as u32 - 8).to_le_bytes();
    data[4..8].copy_from_slice(&size);
    fs::write(path, &data).is_ok()
}

/// The frames in the "data" chunk of a WAV file (fmt's block align), -1 if it is not one.
pub fn wav_data_frames(path: &Path) -> i64 {
    let Ok(data) = fs::read(path) else { return -1 };
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return -1;
    }
    let mut at = 12;
    let mut align = 0u32;
    while at + 8 <= data.len() {
        let tag = &data[at..at + 4];
        let size = u32_at(&data, at + 4) as usize;
        at += 8;
        if tag == b"fmt " && size >= 16 {
            if at + 16 > data.len() {
                return -1;
            }
            align = u16::from_le_bytes([data[at + 12], data[at + 13]]) as u32;
            at += size + (size & 1);
            continue;
        }
        if tag == b"data" {
            return if align > 0 { (size / align as usize) as i64 } else { -1 };
        }
        at += size + (size & 1);
    }
    -1
}

/// What the export does after writing a WAV file: the chunks of `x` appended.
pub fn append_wav_extras(path: &Path, x: &WavExtras, sample_rate: f64) -> bool {
    if !x.loop_region && !x.acid && x.markers.is_empty() {
        return true;
    }
    let frames = wav_data_frames(path);
    if frames < 0 {
        return false;
    }
    append_wav_chunks(path, &wav_extra_chunks(x, sample_rate, frames))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::clip::Clip;
    use lynx_core::song::meter::PPQ;
    use lynx_core::song::project::PlayMode;

    // rea167l_export_wav_extras_match_fl
    #[test]
    fn rea167l_export_wav_extras_match_fl() {
        let fl = "736d706c3c0000000000000000000000945800003c000000000000000000000000000000010000000000000000000200000400000000000089e43b000000\
0000000000006163696418000000040000003c00800000000000b2000000040004000000f042637565204c000000030000000000010010b10200646174\
61000000000000000010b1020001000100206205006461746100000000000000002062050002000100fc170a00646174610000000000000000fc170a00\
4c495354400000006164746c6c61626c0a000000000001005665727365006c61626c0d000000010001004d61726b6572203100006c61626c0b00000002\
00010044726f7020410000746c73744c0000000300000063756520ffff000001000000ff3c90000000000000000000637565200000010001000000ff3d\
90000000000000000000637565200100010001000000ff3e90000000000000000000";
        let want: Vec<u8> = (0..fl.len()).step_by(2).map(|i| u8::from_str_radix(&fl[i..i + 2], 16).unwrap()).collect();
        let x = WavExtras {
            loop_region: true,
            music_frames: 3925130,
            acid: true,
            tempo: 120.0,
            markers: vec![
                Cue { frame: 176400, name: "Verse".into() },
                Cue { frame: 352800, name: String::new() },
                Cue { frame: 661500, name: "Drop A".into() },
            ],
            ..Default::default()
        };
        let got = wav_extra_chunks(&x, 44100.0, 3925359);
        assert_eq!(got.len(), want.len());
        assert_eq!(got, want);

        // from a song: the plain markers only, at their time; tempo and meter
        let mut song = Song::make_default();
        song.bpm = 120.0;
        song.beats_per_bar = 3;
        song.markers().clear();
        song.add_marker(Marker { tick: 8 * PPQ, name: "Verse".into(), ..Default::default() });
        song.add_marker(Marker { tick: 12 * PPQ, numerator: 7, action: Marker::TIME_SIGNATURE, ..Default::default() });
        song.add_marker(Marker { tick: 14 * PPQ, action: Marker::MARKER_LOOP, ..Default::default() });
        let mut o = Options::default();
        o.range = Range::Pattern;
        let e = wav_extras(&song, &o, 44100.0);
        assert!(e.loop_region && !e.acid && e.numerator == 3 && e.denominator == 4 && e.tempo == 120.0);
        o.save_tempo = true;
        o.loop_markers = false;
        o.playlist_markers = false;
        let e = wav_extras(&song, &o, 44100.0);
        assert!(e.acid && !e.loop_region && e.markers.is_empty());
        assert!(wav_extra_chunks(&WavExtras::default(), 44100.0, 100).is_empty());
    }

    // rea167l_export_wav_extras_song_markers
    #[test]
    fn rea167l_export_wav_extras_song_markers() {
        let mut song = Song::make_default();
        song.bpm = 120.0;
        song.markers().clear();
        song.add_marker(Marker { tick: 2 * PPQ, name: "A".into(), ..Default::default() });
        song.add_marker(Marker { tick: 6 * PPQ, ..Default::default() });
        song.mode = PlayMode::Song;
        song.playlist.clear();
        song.playlist.push(Clip { pattern: 0, start: 0, length: 16 * PPQ, ..Default::default() });
        let mut o = Options::default();
        let e = wav_extras(&song, &o, 44100.0);
        assert_eq!(e.markers.len(), 2);
        assert_eq!(e.markers[0].frame, 44100);
        assert_eq!(e.markers[0].name, "A");
        assert_eq!(e.markers[1].frame, 132300);
        assert!(e.markers[1].name.is_empty());
        song.loop_start = 4 * PPQ;
        song.loop_end = 12 * PPQ;
        o.range = Range::Selection;
        let s = wav_extras(&song, &o, 44100.0);
        assert_eq!(s.markers.len(), 1);
        assert_eq!(s.markers[0].frame, 44100);

        // appended to a WAV file: the RIFF size follows, the frames are read back
        let path = std::env::temp_dir().join(format!("lynx_engine_h_extras_{}.wav", std::process::id()));
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(4u32 + 24 + 8 + 10).to_le_bytes());
        w.extend_from_slice(b"WAVE");
        w.extend_from_slice(b"fmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&0x0002_0001u32.to_le_bytes());
        w.extend_from_slice(&44100u32.to_le_bytes());
        w.extend_from_slice(&176400u32.to_le_bytes());
        w.extend_from_slice(&0x0010_0004u32.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&10u32.to_le_bytes());
        w.extend(vec![0u8; 10]);
        fs::write(&path, &w).unwrap();
        assert_eq!(wav_data_frames(&path), 2);
        let x = WavExtras { markers: vec![Cue { frame: 1, name: "m".into() }], ..Default::default() };
        assert!(append_wav_extras(&path, &x, 44100.0));
        let back = fs::read(&path).unwrap();
        assert!(back.len() > 54);
        let riff = u32_at(&back, 4);
        assert_eq!(riff as usize, back.len() - 8);
        assert_eq!(&back[54..58], b"cue ");
        assert_eq!(wav_data_frames(&path), 2);
        fs::remove_file(&path).ok();
    }
}
