//! Port of the platform-independent rules of `src/ui/VideoMediaWindows.cpp`: the picture aperture, the first frame's
//! timestamp as time 0, row addressing, and the audio conversion.
//!
//! Media Foundation, COM and the decoding itself are the host's (Windows only).

/// The picture inside the coded frame (`MF_MT_MINIMUM_DISPLAY_APERTURE`): (left, top, width, height).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Aperture {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

/// The visible picture of a `frame_w` x `frame_h` coded frame, from an optional display aperture. The offsets and the
/// area are clamped into the coded frame; without an aperture the whole frame shows.
pub fn aperture(frame_w: i32, frame_h: i32, display: Option<(i32, i32, i32, i32)>) -> Aperture {
    let mut a = Aperture { left: 0, top: 0, width: frame_w, height: frame_h };
    if let Some((offset_x, offset_y, area_w, area_h)) = display {
        a.left = offset_x.clamp(0, frame_w - 1);
        a.top = offset_y.clamp(0, frame_h - 1);
        a.width = area_w.clamp(1, frame_w - a.left);
        a.height = area_h.clamp(1, frame_h - a.top);
    }
    a
}

/// The first frame's own timestamp (100 ns units) becomes time 0: a real offset only (positive, under 10 s), not a
/// stream that starts late.
pub fn origin_of(first_timestamp_100ns: i64) -> f64 {
    if first_timestamp_100ns > 0 && first_timestamp_100ns < 100_000_000 {
        first_timestamp_100ns as f64 / 1.0e7
    } else {
        0.0
    }
}

/// A sample's timestamp as seconds on the timeline (time 0 = the first frame).
pub fn frame_time(timestamp_100ns: i64, origin: f64) -> f64 {
    timestamp_100ns as f64 / 1.0e7 - origin
}

/// Where `seek(seconds)` asks the reader to go (100 ns units).
pub fn seek_position(seconds: f64, origin: f64) -> i64 {
    ((seconds.max(0.0) + origin) * 1.0e7).round() as i64
}

/// A row's byte offset in a locked buffer: `(y + top) * pitch + left * 4`.
pub fn row_offset(y: i32, pitch: i32, top: i32, left: i32) -> isize {
    (y + top) as isize * pitch as isize + left as isize * 4
}

/// For a bottom-up buffer (negative pitch), the first row read is the last: the base moves by `-pitch * (paddedH - 1)`.
pub fn bottom_up_base(pitch: i32, padded_height: i32) -> isize {
    if pitch < 0 { (-pitch) as isize * (padded_height - 1) as isize } else { 0 }
}

/// RGB32: the fourth byte is undefined; make every pixel opaque.
pub fn force_alpha(bgra: &mut [u8]) {
    for px in bgra.chunks_exact_mut(4) {
        px[3] = 255;
    }
}

/// Interleaved float frames of `channels` channels as stereo: the first two channels, a mono channel twice.
pub fn downmix_stereo(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(interleaved.len() / channels * 2);
    for frame in interleaved.chunks_exact(channels) {
        out.push(frame[0]);
        out.push(if channels > 1 { frame[1] } else { frame[0] });
    }
    out
}

/// What the native sample decoder accepts: 1..64 channels, a rate, 32-bit float samples.
pub fn samples_layout_valid(channels: i32, rate: f64, bits: i32) -> bool {
    (1..=64).contains(&channels) && rate > 0.0 && bits == 32
}

/// The stereo float stream at `file_rate` as interleaved i16 at `rate` (linear interpolation when the reader did not
/// resample).
pub fn resample_stereo_to_i16(stereo: &[f32], file_rate: f64, rate: f64) -> Vec<i16> {
    let in_frames = stereo.len() / 2;
    if in_frames == 0 || file_rate <= 0.0 || rate <= 0.0 {
        return Vec::new();
    }
    let ratio = file_rate / rate;
    let out_frames = (in_frames as f64 / ratio).floor() as usize;
    let to_int = |v: f32| (v.clamp(-1.0, 1.0) as f64 * 32767.0).round() as i16;
    let mut out = Vec::with_capacity(out_frames * 2);
    for o in 0..out_frames {
        let pos = o as f64 * ratio;
        let i = pos as usize;
        let frac = (pos - i as f64) as f32;
        let j = (i + 1).min(in_frames - 1);
        for c in 0..2 {
            let a = stereo[i * 2 + c];
            let b = stereo[j * 2 + c];
            out.push(to_int(a * (1.0 - frac) + b * frac));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aperture_is_clamped_into_the_coded_frame() {
        assert_eq!(aperture(1920, 1088, None), Aperture { left: 0, top: 0, width: 1920, height: 1088 });
        assert_eq!(aperture(1920, 1088, Some((0, 0, 1920, 1080))), Aperture { left: 0, top: 0, width: 1920, height: 1080 });
        // offsets past the frame: kept one pixel in, the area inside what is left
        assert_eq!(aperture(100, 50, Some((500, -10, 999, 0))), Aperture { left: 99, top: 0, width: 1, height: 1 });
    }

    #[test]
    fn first_frame_is_time_zero() {
        assert_eq!(origin_of(0), 0.0);
        assert_eq!(origin_of(800_000), 0.08);
        assert_eq!(origin_of(100_000_000), 0.0); // 10 s: a stream that starts late
        assert!((frame_time(1_000_000, 0.08) - 0.02).abs() < 1e-9);
        assert_eq!(seek_position(-1.0, 0.08), 800_000);
        assert_eq!(seek_position(2.0, 0.0), 20_000_000);
    }

    #[test]
    fn rows_and_alpha() {
        assert_eq!(row_offset(2, 100, 1, 3), 3 * 100 + 12);
        assert_eq!(bottom_up_base(-100, 10), 900);
        assert_eq!(bottom_up_base(100, 10), 0);
        let mut px = [1u8, 2, 3, 0, 4, 5, 6, 7];
        force_alpha(&mut px);
        assert_eq!(px, [1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn stereo_and_rate_conversion() {
        assert_eq!(downmix_stereo(&[1.0, 2.0, 3.0], 1), vec![1.0, 1.0, 2.0, 2.0, 3.0, 3.0]);
        assert_eq!(downmix_stereo(&[1.0, 2.0, 3.0, 4.0], 2), vec![1.0, 2.0, 3.0, 4.0]);
        assert!(samples_layout_valid(2, 48000.0, 32));
        assert!(!samples_layout_valid(0, 48000.0, 32));
        assert!(!samples_layout_valid(65, 48000.0, 32));
        assert!(!samples_layout_valid(2, 0.0, 32));
        assert!(!samples_layout_valid(2, 48000.0, 16));
        // the same rate: unchanged (to i16)
        let same = resample_stereo_to_i16(&[0.5, -0.5, 1.0, -1.0], 48000.0, 48000.0);
        assert_eq!(same.len(), 4);
        assert_eq!(same[0], 16384); // 0.5 * 32767 rounded
        // half the rate: every other frame, interpolated
        let half = resample_stereo_to_i16(&[0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0], 48000.0, 24000.0);
        assert_eq!(half.len(), 4);
        assert_eq!(half[0], 0);
    }
}
