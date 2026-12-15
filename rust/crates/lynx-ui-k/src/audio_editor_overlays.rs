//! The audio editor's envelope, overlay and info-strip painting decisions.
//!
//! Port of the pure parts of `src/ui/AudioEditor.cpp`: the envelope modes and their menu, the envelope ↔ screen
//! mapping, point / tension-handle hit tests, drag laws and readouts, the sampled curve and handle positions
//! (`paintEnvelopes`), the marker / loop / selection / playhead lines and record badge (`paintOverlays`), the info
//! line's parts (`paintInfo`) and the info strip's bit depth and tempo (`paintStrip`). JUCE drawing stays with the
//! host.

use lynx_engine::audio_edit as ae;
use lynx_engine::audio_edit_tools::envelope_gain;
use lynx_engine_g::auto_warp;

/// What the mouse edits: the waveform or one of the envelopes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EnvMode {
    #[default]
    Wave,
    Volume,
    Panning,
    Separation,
    Mix,
    Scratch,
}

/// `envModeName`: FL's button captions.
pub fn env_mode_name(m: EnvMode) -> &'static str {
    match m {
        EnvMode::Wave => "Edit: Wave",
        EnvMode::Volume => "Edit: Volume",
        EnvMode::Panning => "Edit: Panning",
        EnvMode::Separation => "Edit: Stereo sep",
        EnvMode::Mix => "Edit: Paste mix",
        EnvMode::Scratch => "Edit: Scratch",
    }
}

/// `envModeMenu`: `(mode, enabled, selected)` in menu order. Panning and separation need stereo; the paste-mix and
/// scratch modes appear only while they are current.
pub fn env_mode_menu(channels: usize, current: EnvMode) -> Vec<(EnvMode, bool, bool)> {
    let mut items = Vec::new();
    for mode in [EnvMode::Wave, EnvMode::Volume, EnvMode::Panning, EnvMode::Separation] {
        let enabled = mode == EnvMode::Wave || channels > 1 || mode == EnvMode::Volume;
        items.push((mode, enabled, current == mode));
    }
    if matches!(current, EnvMode::Mix | EnvMode::Scratch) {
        items.push((current, true, true));
    }
    items
}

/// `currentEnvelope`: the document's envelope the mode edits (wave and volume both edit the volume one).
pub fn current_envelope<'a>(doc: &'a ae::Document, mode: EnvMode) -> &'a ae::Envelope {
    match mode {
        EnvMode::Panning => &doc.pan_envelope,
        EnvMode::Separation => &doc.separation_envelope,
        EnvMode::Mix => &doc.mix_envelope,
        EnvMode::Scratch => &doc.scratch_envelope,
        EnvMode::Wave | EnvMode::Volume => &doc.volume_envelope,
    }
}

/// `envY`: an envelope value 0…1 to a y in the wave area (4 px margins).
pub fn env_y(y: f64, wave: (f32, f32, f32, f32)) -> f32 {
    let bottom = wave.1 + wave.3;
    bottom - 4.0 - y as f32 * (wave.3 - 8.0)
}

/// `envValue`: a y back to an envelope value, held to 0…1.
pub fn env_value(py: f32, wave: (f32, f32, f32, f32)) -> f64 {
    let bottom = wave.1 + wave.3;
    (((bottom - 4.0 - py) / (wave.3 - 8.0)) as f64).clamp(0.0, 1.0)
}

/// `envX`: an envelope x 0…1 to a screen x.
pub fn env_x(x: f64, frames: i64, frame_to_x: impl Fn(f64) -> f32) -> f32 {
    frame_to_x(x * (frames - 1).max(1) as f64)
}

/// `envPosition`: a screen x back to an envelope x, held to 0…1.
pub fn env_position(px: i32, frames: i64, x_to_frame: impl Fn(i32) -> i64) -> f64 {
    (x_to_frame(px) as f64 / (frames - 1).max(1) as f64).clamp(0.0, 1.0)
}

fn env_point(p: &ae::EnvPoint, frames: i64, frame_to_x: impl Fn(f64) -> f32, wave: (f32, f32, f32, f32)) -> (f32, f32) {
    (env_x(p.x, frames, &frame_to_x), env_y(p.y, wave))
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// `envelopeHit`: the point within 7 px, else -1.
pub fn envelope_hit(points: &[ae::EnvPoint], p: (f32, f32), frames: i64, frame_to_x: impl Fn(f64) -> f32, wave: (f32, f32, f32, f32)) -> i32 {
    for (i, point) in points.iter().enumerate() {
        if distance(env_point(point, frames, &frame_to_x, wave), p) < 7.0 {
            return i as i32;
        }
    }
    -1
}

/// `envelopeHandleHit`: the segment end whose hollow tension handle is within 6 px (segments under 14 px wide have
/// none), else -1.
pub fn envelope_handle_hit(
    env: &ae::Envelope,
    p: (f32, f32),
    frames: i64,
    frame_to_x: impl Fn(f64) -> f32,
    wave: (f32, f32, f32, f32),
) -> i32 {
    for i in 1..env.points.len() {
        let (a, b) = (&env.points[i - 1], &env.points[i]);
        if env_x(b.x, frames, &frame_to_x) - env_x(a.x, frames, &frame_to_x) < 14.0 {
            continue;
        }
        let mx = 0.5 * (a.x + b.x);
        let handle = (env_x(mx, frames, &frame_to_x), env_y(env.at(mx), wave));
        if distance(handle, p) < 6.0 {
            return i as i32;
        }
    }
    -1
}

/// `envelopeMouseDrag` on a tension handle: the start tension bent by 120 px, up or down following the segment.
pub fn bend_tension(points: &[ae::EnvPoint], index: usize, start_y: f32, start_tension: f32, pointer_y: f32) -> Option<f32> {
    if index == 0 || index >= points.len() {
        return None;
    }
    let rising = points[index].y >= points[index - 1].y;
    let bend = (pointer_y - start_y) / 120.0 * if rising { 1.0 } else { -1.0 };
    Some((start_tension + bend).clamp(-1.0, 1.0))
}

/// `envelopeMouseDrag` on a point: x between its neighbours (or 0…1 at the ends), y from the pointer.
pub fn drag_point(points: &[ae::EnvPoint], index: usize, position: f64, value: f64) -> Option<(f64, f64)> {
    if index >= points.len() {
        return None;
    }
    let lo = if index > 0 { points[index - 1].x } else { 0.0 };
    let hi = if index + 1 < points.len() { points[index + 1].x } else { 1.0 };
    Some((position.clamp(lo, hi), value))
}

/// The status line a point drag shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EnvReadout {
    VolumeDb(f32),
    ClipboardPercent(i32),
    PlaySeconds(f64),
    Pan(i32),
    Separation(i32),
}

/// `envelopeMouseDrag`'s readout for `y`.
pub fn env_readout(mode: EnvMode, y: f64, frames: i64, sample_rate: f64) -> EnvReadout {
    let pct = |v: f64| (v * 100.0).round() as i32;
    match mode {
        EnvMode::Volume | EnvMode::Wave => EnvReadout::VolumeDb(20.0 * envelope_gain(y).max(1.0e-6).log10()),
        EnvMode::Mix => EnvReadout::ClipboardPercent(pct(y)),
        EnvMode::Scratch => EnvReadout::PlaySeconds(y * frames as f64 / sample_rate),
        EnvMode::Panning => EnvReadout::Pan(pct(y * 2.0 - 1.0)),
        EnvMode::Separation => EnvReadout::Separation(pct(y * 2.0 - 1.0)),
    }
}

/// One envelope the painter considers.
#[derive(Clone, Copy, Debug)]
pub struct EnvLane<'a> {
    pub mode: EnvMode,
    pub envelope: &'a ae::Envelope,
    pub active: bool,
}

/// `paintEnvelopes`' lanes in FL's order: nonempty ones, plus the active one even when empty (it draws the neutral
/// line).
pub fn envelope_lanes<'a>(doc: &'a ae::Document, active: EnvMode) -> Vec<EnvLane<'a>> {
    let lanes = [
        (EnvMode::Volume, &doc.volume_envelope),
        (EnvMode::Panning, &doc.pan_envelope),
        (EnvMode::Separation, &doc.separation_envelope),
        (EnvMode::Mix, &doc.mix_envelope),
        (EnvMode::Scratch, &doc.scratch_envelope),
    ];
    lanes
        .into_iter()
        .filter(|(mode, env)| !env.empty() || *mode == active)
        .map(|(mode, envelope)| EnvLane { mode, envelope, active: mode == active })
        .collect()
}

/// The curve the painter strokes, sampled every 2 px across the wave area.
pub fn envelope_curve(env: &ae::Envelope, frames: i64, frame_to_x: impl Fn(f64) -> f32, x_to_frame: impl Fn(i32) -> i64, wave: (f32, f32, f32, f32)) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let mut x = wave.0 as i32;
    while x <= (wave.0 + wave.2) as i32 {
        out.push((x as f32, env_y(env.at(env_position(x, frames, &x_to_frame)), wave)));
        x += 2;
    }
    out
}

/// The hollow tension handles the active envelope draws (segments at least 14 px wide).
pub fn envelope_handles(env: &ae::Envelope, frames: i64, frame_to_x: impl Fn(f64) -> f32, wave: (f32, f32, f32, f32)) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    for i in 1..env.points.len() {
        let (a, b) = (&env.points[i - 1], &env.points[i]);
        if env_x(b.x, frames, &frame_to_x) - env_x(a.x, frames, &frame_to_x) < 14.0 {
            continue;
        }
        let mx = 0.5 * (a.x + b.x);
        out.push((env_x(mx, frames, &frame_to_x), env_y(env.at(mx), wave)));
    }
    out
}

/// A vertical line `paintOverlays` draws, in drawing order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayLine {
    MarkerStart(i64),
    MarkerEnd(i64),
    LoopStart(i64),
    LoopEnd(i64),
    SelectionStart(i64),
    SelectionEnd(i64),
    Cursor(i64),
    Playhead(i64),
}

/// `paintOverlays`' lines: markers (when shown), the loop (when shown), the selection's edges or the cursor, then the
/// playing head (or, stopped, the launched clip's).
#[allow(clippy::too_many_arguments)]
pub fn overlay_lines(
    markers: &[ae::Marker],
    selection: ae::Range,
    cursor: i64,
    loop_range: (i64, i64),
    view_regions: bool,
    view_loop: bool,
    playing_head: Option<i64>,
    launched_head: Option<i64>,
) -> Vec<OverlayLine> {
    let mut out = Vec::new();
    if view_regions {
        for m in markers {
            out.push(OverlayLine::MarkerStart(m.start));
            if m.is_region() {
                out.push(OverlayLine::MarkerEnd(m.end));
            }
        }
    }
    if view_loop && loop_range.0 >= 0 && loop_range.1 > loop_range.0 {
        out.push(OverlayLine::LoopStart(loop_range.0));
        out.push(OverlayLine::LoopEnd(loop_range.1));
    }
    if !selection.empty() {
        out.push(OverlayLine::SelectionStart(selection.start));
        out.push(OverlayLine::SelectionEnd(selection.end));
    } else {
        out.push(OverlayLine::Cursor(cursor));
    }
    if let Some(head) = playing_head.filter(|h| *h >= 0) {
        out.push(OverlayLine::Playhead(head));
    } else if let Some(head) = launched_head.filter(|h| *h >= 0) {
        out.push(OverlayLine::Playhead(head));
    }
    out
}

/// The recording state the badge shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecState {
    #[default]
    Idle,
    Waiting,
    Recording,
}

/// `paintOverlays`' record badge: its rectangle and text, or none when idle.
pub fn record_badge(state: RecState, wave: (f32, f32, f32, f32)) -> Option<((f32, f32, f32, f32), &'static str)> {
    match state {
        RecState::Idle => None,
        RecState::Waiting => Some(((wave.0 + 8.0, wave.1 + 8.0, 150.0, 20.0), "Waiting...")),
        RecState::Recording => Some(((wave.0 + 8.0, wave.1 + 8.0, 70.0, 20.0), "REC")),
    }
}

/// `paintInfo`'s parts, left to right: rate / channels / length (without the info strip), the selection or cursor,
/// and the peak.
#[allow(clippy::too_many_arguments)]
pub fn info_parts(
    sample_rate: f64,
    channels: usize,
    frames: i64,
    strip_shown: bool,
    selection: ae::Range,
    cursor: i64,
    peak: f32,
    format_time: impl Fn(i64) -> String,
) -> Vec<String> {
    let mut parts = Vec::new();
    if !strip_shown {
        parts.push(format!("{} Hz", sample_rate.round() as i64));
        parts.push(if channels > 1 { "Stereo" } else { "Mono" }.to_string());
        parts.push(format!("Length {}", format_time(frames)));
    }
    if !selection.empty() {
        parts.push(format!(
            "Selection {} - {} ({})",
            format_time(selection.start),
            format_time(selection.end),
            format_time(selection.length())
        ));
    } else {
        parts.push(format!("Cursor {}", format_time(cursor)));
    }
    parts.push(if peak > 0.0 { format!("Peak {:.1} dB", 20.0 * peak.log10()) } else { "Peak -inf dB".into() });
    parts
}

/// The info line's text: its parts joined by FL's separator.
pub fn info_text(parts: &[String]) -> String {
    parts.join("   |   ")
}

/// `paintStrip`'s bit-depth text: the file's own bits when known, else the document's format.
pub fn strip_bits(file_bits: i32, format: ae::WavFormat) -> String {
    if file_bits > 0 {
        return file_bits.to_string();
    }
    match format {
        ae::WavFormat::Int16 => "16",
        ae::WavFormat::Int24 => "24",
        ae::WavFormat::Float32 => "32",
    }
    .to_string()
}

/// `paintStrip`'s tempo: the one in the title (else the file name), or the song's while the warp markers lock the
/// audio to it.
pub fn strip_tempo(title: &str, file_stem: &str, synced: bool, song_bpm: f64) -> f64 {
    let name = if title.is_empty() { file_stem } else { title };
    let bpm = auto_warp::bpm_in_name(name);
    if synced {
        song_bpm
    } else {
        bpm
    }
}

/// `paintStrip`'s tempo text: no decimals within 0.005 of a whole BPM, else two.
pub fn strip_tempo_text(bpm: f64) -> String {
    if !(bpm > 0.0) {
        return "-".into();
    }
    if (bpm - bpm.round()).abs() < 0.005 {
        format!("{:.0} BPM", bpm)
    } else {
        format!("{:.2} BPM", bpm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave() -> (f32, f32, f32, f32) {
        (0.0, 0.0, 200.0, 100.0)
    }

    fn id_x(v: f64) -> f32 {
        v as f32
    }

    fn id_frame(v: i32) -> i64 {
        v as i64
    }

    fn pt(x: f64, y: f64) -> ae::EnvPoint {
        ae::EnvPoint { x, y, tension: 0.0 }
    }

    #[test]
    fn modes_name_and_menu_follow_the_channels() {
        assert_eq!(env_mode_name(EnvMode::Wave), "Edit: Wave");
        assert_eq!(env_mode_name(EnvMode::Separation), "Edit: Stereo sep");
        let mono = env_mode_menu(1, EnvMode::Wave);
        assert_eq!(mono, [(EnvMode::Wave, true, true), (EnvMode::Volume, true, false), (EnvMode::Panning, false, false), (EnvMode::Separation, false, false)]);
        let stereo = env_mode_menu(2, EnvMode::Panning);
        assert!(stereo.iter().all(|(_, enabled, _)| *enabled));
        assert!(stereo.iter().any(|(m, _, selected)| *m == EnvMode::Panning && *selected));
        // the paste-mix mode is listed only while it is current
        assert!(env_mode_menu(1, EnvMode::Wave).iter().all(|(m, _, _)| *m != EnvMode::Mix));
        assert_eq!(env_mode_menu(1, EnvMode::Mix).last(), Some(&(EnvMode::Mix, true, true)));
    }

    #[test]
    fn the_document_envelope_follows_the_mode() {
        let mut doc = ae::Document::new();
        doc.volume_envelope = ae::Envelope::flat(0.1);
        doc.pan_envelope = ae::Envelope::flat(0.2);
        doc.separation_envelope = ae::Envelope::flat(0.3);
        doc.mix_envelope = ae::Envelope::flat(0.4);
        doc.scratch_envelope = ae::Envelope::flat(0.5);
        assert_eq!(current_envelope(&doc, EnvMode::Wave).points[0].y, 0.1);
        assert_eq!(current_envelope(&doc, EnvMode::Volume).points[0].y, 0.1);
        assert_eq!(current_envelope(&doc, EnvMode::Panning).points[0].y, 0.2);
        assert_eq!(current_envelope(&doc, EnvMode::Separation).points[0].y, 0.3);
        assert_eq!(current_envelope(&doc, EnvMode::Mix).points[0].y, 0.4);
        assert_eq!(current_envelope(&doc, EnvMode::Scratch).points[0].y, 0.5);
    }

    #[test]
    fn envelope_values_map_to_the_wave_area() {
        let w = wave();
        // 4 px margins: y 1 is 4, y 0 is 96, the middle 50
        assert_eq!(env_y(0.0, w), 96.0);
        assert_eq!(env_y(1.0, w), 4.0);
        assert_eq!(env_y(0.5, w), 50.0);
        assert_eq!(env_value(50.0, w), 0.5);
        assert_eq!(env_value(-100.0, w), 1.0, "held");
        assert_eq!(env_value(1000.0, w), 0.0);
        // x is over frames - 1, and a one-frame file still divides by one
        assert_eq!(env_x(0.5, 101, id_x), 50.0);
        assert_eq!(env_x(0.5, 0, id_x), 0.5);
        assert_eq!(env_position(50, 101, id_frame), 0.5);
        assert_eq!(env_position(-5, 101, id_frame), 0.0);
    }

    #[test]
    fn points_and_handles_hit_within_their_reach() {
        let points = [pt(0.0, 0.5), pt(0.5, 0.5), pt(1.0, 0.5)];
        let w = wave();
        assert_eq!(envelope_hit(&points, (50.0, 50.0), 101, id_x, w), 1);
        assert_eq!(envelope_hit(&points, (50.0, 60.0), 101, id_x, w), -1, "7 px is the reach");
        let env = ae::Envelope { points: points.to_vec() };
        // the segment 0…0.5 is 50 px wide: its middle handle is at 25
        assert_eq!(envelope_handle_hit(&env, (25.0, 50.0), 101, id_x, w), 1);
        // a segment under 14 px has no handle
        let narrow = ae::Envelope { points: vec![pt(0.0, 0.5), pt(0.05, 0.5)] };
        assert_eq!(envelope_handle_hit(&narrow, (2.5, 50.0), 101, id_x, w), -1);
    }

    #[test]
    fn dragging_bends_and_holds_between_neighbours() {
        let points = [pt(0.0, 0.2), pt(0.5, 0.8), pt(1.0, 0.2)];
        // rising segment: down the pointer is more tension
        assert_eq!(bend_tension(&points, 1, 50.0, 0.0, 110.0), Some(0.5));
        // falling segment: the sign turns
        assert_eq!(bend_tension(&points, 2, 50.0, 0.0, 110.0), Some(-0.5));
        assert_eq!(bend_tension(&points, 2, 50.0, 0.9, 400.0), Some(-1.0), "held");
        assert_eq!(bend_tension(&points, 0, 0.0, 0.0, 0.0), None);
        assert_eq!(drag_point(&points, 1, 0.9, 0.3), Some((0.9, 0.3)));
        assert_eq!(drag_point(&points, 1, -1.0, 0.3), Some((0.0, 0.3)), "left of the previous");
        assert_eq!(drag_point(&points, 2, 9.0, 0.3), Some((1.0, 0.3)));
        assert_eq!(drag_point(&points, 9, 0.0, 0.0), None);
    }

    #[test]
    fn the_readout_names_each_mode() {
        assert_eq!(env_readout(EnvMode::Mix, 0.25, 1000, 1000.0), EnvReadout::ClipboardPercent(25));
        assert_eq!(env_readout(EnvMode::Scratch, 0.5, 1000, 1000.0), EnvReadout::PlaySeconds(0.5));
        assert_eq!(env_readout(EnvMode::Panning, 1.0, 1000, 1000.0), EnvReadout::Pan(100));
        assert_eq!(env_readout(EnvMode::Separation, 0.0, 1000, 1000.0), EnvReadout::Separation(-100));
        // volume 0.5 is unity gain (0 dB); 0 is +Infinity? no: 0 gain is -inf, held at 1e-6
        if let EnvReadout::VolumeDb(db) = env_readout(EnvMode::Volume, 0.5, 1000, 1000.0) {
            assert!(db.abs() < 1e-5);
        } else {
            panic!("volume");
        }
        if let EnvReadout::VolumeDb(db) = env_readout(EnvMode::Volume, 0.0, 1000, 1000.0) {
            assert!(db.is_finite() && db < -100.0);
        }
    }

    #[test]
    fn painting_takes_the_lanes_curve_and_handles() {
        let mut doc = ae::Document::new();
        doc.volume_envelope = ae::Envelope { points: vec![pt(0.0, 0.5), pt(1.0, 0.5)] };
        doc.mix_envelope = ae::Envelope::flat(0.25);
        let lanes = envelope_lanes(&doc, EnvMode::Panning);
        assert_eq!(lanes.iter().map(|l| l.mode).collect::<Vec<_>>(), [EnvMode::Volume, EnvMode::Panning, EnvMode::Mix]);
        assert!(lanes[1].envelope.empty() && lanes[1].active, "the active empty lane draws its neutral line");
        assert!(!lanes[0].active);
        let curve = envelope_curve(&doc.volume_envelope, 101, id_x, id_frame, wave());
        assert_eq!(curve.len(), 101);
        assert_eq!(curve[0], (0.0, 50.0));
        assert_eq!(curve[100], (200.0, 50.0));
        let handles = envelope_handles(&doc.volume_envelope, 101, id_x, wave());
        assert_eq!(handles, [(50.0, 50.0)]);
    }

    #[test]
    fn overlay_lines_follow_what_is_shown() {
        let markers = [ae::Marker { start: 10, end: 20, ..ae::Marker::default() }, ae::Marker { start: 30, end: 30, ..ae::Marker::default() }];
        let lines = overlay_lines(&markers, ae::Range::new(5, 15), 7, (100, 200), true, true, Some(40), Some(60));
        assert_eq!(
            lines,
            [
                OverlayLine::MarkerStart(10),
                OverlayLine::MarkerEnd(20),
                OverlayLine::MarkerStart(30),
                OverlayLine::LoopStart(100),
                OverlayLine::LoopEnd(200),
                OverlayLine::SelectionStart(5),
                OverlayLine::SelectionEnd(15),
                OverlayLine::Playhead(40)
            ]
        );
        // no regions shown, no loop shown, no selection: the cursor; stopped: the launched head
        let lines = overlay_lines(&markers, ae::Range::new(0, 0), 7, (0, 0), false, false, None, Some(60));
        assert_eq!(lines, [OverlayLine::Cursor(7), OverlayLine::Playhead(60)]);
        // the playing head wins, a negative one is ignored
        assert_eq!(overlay_lines(&[], ae::Range::new(0, 0), 0, (0, 0), true, true, Some(-1), Some(60)), [OverlayLine::Cursor(0), OverlayLine::Playhead(60)]);
        assert_eq!(overlay_lines(&[], ae::Range::new(0, 0), 0, (0, 0), true, true, Some(40), Some(60)), [OverlayLine::Cursor(0), OverlayLine::Playhead(40)]);
    }

    #[test]
    fn the_record_badge_is_only_there_while_recording() {
        let w = wave();
        assert_eq!(record_badge(RecState::Idle, w), None);
        assert_eq!(record_badge(RecState::Waiting, w), Some(((8.0, 8.0, 150.0, 20.0), "Waiting...")));
        assert_eq!(record_badge(RecState::Recording, w), Some(((8.0, 8.0, 70.0, 20.0), "REC")));
    }

    #[test]
    fn the_info_line_lists_its_parts() {
        let short = |f: i64| format!("{f}f");
        let parts = info_parts(44100.0, 2, 1000, false, ae::Range::new(10, 40), 0, 0.5, short);
        assert_eq!(parts, ["44100 Hz", "Stereo", "Length 1000f", "Selection 10f - 40f (30f)", "Peak -6.0 dB"]);
        assert_eq!(info_text(&parts), "44100 Hz   |   Stereo   |   Length 1000f   |   Selection 10f - 40f (30f)   |   Peak -6.0 dB");
        // with the info strip the rate / channels / length are up there; no selection shows the cursor
        let parts = info_parts(1000.0, 1, 100, true, ae::Range::new(0, 0), 7, 0.0, short);
        assert_eq!(parts, ["Cursor 7f", "Peak -inf dB"]);
    }

    #[test]
    fn the_strip_shows_bits_and_tempo() {
        assert_eq!(strip_bits(0, ae::WavFormat::Int16), "16");
        assert_eq!(strip_bits(0, ae::WavFormat::Int24), "24");
        assert_eq!(strip_bits(0, ae::WavFormat::Float32), "32");
        assert_eq!(strip_bits(8, ae::WavFormat::Float32), "8", "the file's own bits win");
        assert_eq!(strip_tempo("", "loop 100 bpm", false, 120.0), 100.0);
        assert_eq!(strip_tempo("Break 87 bpm", "ignored", false, 120.0), 87.0);
        assert_eq!(strip_tempo("", "loop 100 bpm", true, 120.0), 120.0, "warp-synced: the song's");
        assert_eq!(strip_tempo("", "no tempo", false, 120.0), 0.0);
        assert_eq!(strip_tempo_text(100.0), "100 BPM");
        assert_eq!(strip_tempo_text(100.25), "100.25 BPM");
        assert_eq!(strip_tempo_text(0.0), "-");
    }
}
