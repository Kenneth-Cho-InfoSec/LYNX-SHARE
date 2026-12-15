//! Port of `src/core/StripSilence.h`: the Playlist audio clip menu's "Split at silence".
//!
//! It cuts a clip where its audio stays below a threshold and leaves the quiet parts out: the
//! remaining clips play the same audio at the same time and the file is not changed. The
//! threshold is measured in 5 ms windows, a quiet stretch shorter than the minimum silence stays
//! inside the clip, and each remaining clip gets its pre-roll / post-roll (clips that then overlap
//! join). Tests from `tests/Community190hpTests.inc`.

use lynx_core::song::Clip;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub threshold_db: f32,
    pub min_silence_ms: f64,
    pub pre_roll_ms: f64,
    pub post_roll_ms: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self { threshold_db: -40.0, min_silence_ms: 200.0, pre_roll_ms: 10.0, post_roll_ms: 50.0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub from: i64,
    pub to: i64,
}

/// The parts of frames `[from, to)` to keep, in frames. Empty means all of it is quiet; one span
/// `[from, to)` means there is no silence to strip. `right` may be the same samples as `left`
/// (mono).
pub fn kept_spans(
    left: &[f32],
    right: Option<&[f32]>,
    frames: i64,
    rate: f64,
    from: i64,
    to: i64,
    o: &Options,
) -> Vec<Span> {
    let mut out = Vec::new();
    let from = from.clamp(0, frames);
    let to = to.clamp(from, frames);
    if to <= from || !(rate > 0.0) {
        return out;
    }
    let threshold = 10.0f32.powf(o.threshold_db.clamp(-120.0, 0.0) / 20.0);
    let window = ((rate * 0.005) as i64).max(16);
    let min_gap = (o.min_silence_ms.max(0.0) * 0.001 * rate) as i64;
    let pre = (o.pre_roll_ms.max(0.0) * 0.001 * rate) as i64;
    let post = (o.post_roll_ms.max(0.0) * 0.001 * rate) as i64;

    // the sound: runs of windows whose peak reaches the threshold
    let mut loud: Vec<Span> = Vec::new();
    let mut w = from;
    while w < to {
        let e = to.min(w + window);
        let mut peak = 0.0f32;
        for i in w as usize..e as usize {
            peak = peak.max(left[i].abs());
            if let Some(r) = right {
                peak = peak.max(r[i].abs());
            }
        }
        if peak >= threshold {
            if let Some(last) = loud.last_mut() {
                if last.to == w {
                    last.to = e;
                    w = e;
                    continue;
                }
            }
            loud.push(Span { from: w, to: e });
        }
        w = e;
    }
    // a quiet stretch shorter than the minimum stays inside (a quiet start or end is cut
    // whatever its length)
    for s in loud {
        match out.last_mut() {
            Some(last) if s.from - last.to < min_gap => last.to = s.to,
            _ => out.push(s),
        }
    }
    // the rolls, then the spans that now touch join
    let mut rolled: Vec<Span> = Vec::new();
    for mut s in out {
        s.from = from.max(s.from - pre);
        s.to = to.min(s.to + post);
        match rolled.last_mut() {
            Some(last) if s.from <= last.to => last.to = last.to.max(s.to),
            _ => rolled.push(s),
        }
    }
    rolled
}

/// Clip `index` becomes the clips of `pieces` (ticks from the clip's start, inside
/// `[0, length)`); the parts between them go. Each new clip plays its part of the file where it
/// played before (start and offset move together). The first piece keeps the clip's place in the
/// list, the others are appended. The clip's fade in stays on the first piece if it starts with
/// the clip, its fade out on the last one if it ends with it. Returns the clips' indices (empty:
/// unchanged).
pub fn split_clip(clips: &mut Vec<Clip>, index: i32, pieces: Vec<Span>) -> Vec<i32> {
    if index < 0 || index >= clips.len() as i32 {
        return Vec::new();
    }
    let clip = clips[index as usize].clone();
    let pieces: Vec<Span> = pieces
        .into_iter()
        .map(|p| Span { from: p.from.clamp(0, clip.length), to: p.to.clamp(p.from, clip.length) })
        .filter(|p| p.to - p.from >= 1)
        .collect();
    if pieces.is_empty() || (pieces.len() == 1 && pieces[0].from == 0 && pieces[0].to == clip.length) {
        return Vec::new();
    }
    let mut made = Vec::new();
    for (k, p) in pieces.into_iter().enumerate() {
        let mut c = clip.clone();
        c.start = clip.start + p.from;
        c.offset = clip.offset + p.from;
        c.length = p.to - p.from;
        c.fade_in = if p.from == 0 { clip.fade_in.min(c.length) } else { 0 };
        c.fade_out = if p.to == clip.length { clip.fade_out.min(c.length - c.fade_in) } else { 0 };
        if p.from != 0 {
            c.fade_in_tension = 0.0;
        }
        if p.to != clip.length {
            c.fade_out_tension = 0.0;
        }
        c.crossfade_in = 0; // (automatic crossfades are worked out again after the edit)
        c.crossfade_out = 0;
        if k == 0 {
            clips[index as usize] = c;
            made.push(index);
        } else {
            clips.push(c);
            made.push(clips.len() as i32 - 1);
        }
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C++ `c190hp_split_at_silence_finds_the_sound` (tests/Community190hpTests.inc).
    #[test]
    fn split_at_silence_finds_the_sound() {
        let rate = 48000.0;
        // 0.5 s silence, 1 s tone, 0.1 s pause (below the minimum silence), 0.5 s tone, 1 s
        // silence, 0.25 s tone, 0.4 s silence
        let mut a: Vec<f32> = Vec::new();
        let mut add = |seconds: f64, level: f32| {
            let n = (seconds * rate) as usize;
            for _ in 0..n {
                let i = a.len() as f64;
                a.push(level * (2.0 * std::f64::consts::PI * 220.0 * i / rate).sin() as f32);
            }
        };
        add(0.5, 0.0);
        add(1.0, 0.5);
        add(0.1, 0.001);
        add(0.5, 0.5);
        add(1.0, 0.0001);
        add(0.25, 0.5);
        add(0.4, 0.0);
        let mut o = Options::default(); // -40 dB, 200 ms, 10 ms pre, 50 ms post
        let kept = kept_spans(&a, None, a.len() as i64, rate, 0, a.len() as i64, &o);
        assert_eq!(kept.len(), 2);
        let near = |frames: i64, seconds: f64| (frames as f64 / rate - seconds).abs() < 0.012;
        assert!(near(kept[0].from, 0.5 - 0.010) && near(kept[0].to, 2.1 + 0.050));
        assert!(near(kept[1].from, 3.1 - 0.010) && near(kept[1].to, 3.35 + 0.050));
        // a shorter minimum splits at the pause too; a lower threshold keeps the -80 dB hiss
        o.min_silence_ms = 50.0;
        assert_eq!(kept_spans(&a, Some(&a), a.len() as i64, rate, 0, a.len() as i64, &o).len(), 3);
        o.min_silence_ms = 200.0;
        o.threshold_db = -90.0;
        let hiss = kept_spans(&a, None, a.len() as i64, rate, 0, a.len() as i64, &o);
        assert_eq!(hiss.len(), 1);
        assert!(near(hiss[0].from, 0.49) && near(hiss[0].to, 3.40));
        // all quiet; a range inside the file; long rolls join the pieces
        o.threshold_db = -3.0;
        assert!(kept_spans(&a, None, a.len() as i64, rate, 0, a.len() as i64, &o).is_empty());
        o = Options::default();
        let inner = kept_spans(&a, None, a.len() as i64, rate, rate as i64, 3 * rate as i64, &o);
        assert_eq!(inner.len(), 1);
        assert_eq!(inner[0].from, rate as i64);
        o.pre_roll_ms = 600.0;
        o.post_roll_ms = 500.0;
        assert_eq!(kept_spans(&a, None, a.len() as i64, rate, 0, a.len() as i64, &o).len(), 1);
    }

    /// C++ `c190hp_split_at_silence_cuts_the_clip` (tests/Community190hpTests.inc).
    #[test]
    fn split_at_silence_cuts_the_clip() {
        let mut clips = vec![Clip::default(); 2];
        {
            let c = &mut clips[1];
            c.kind = lynx_core::song::ClipKind::Audio;
            c.start = 1000;
            c.offset = 200;
            c.length = 960;
            c.fade_in = 30;
            c.fade_out = 40;
            c.gain = 0.5;
        }
        let made = split_clip(&mut clips, 1, vec![Span { from: 0, to: 100 }, Span { from: 300, to: 500 }, Span { from: 900, to: 960 }]);
        assert_eq!(made, vec![1, 2, 3]);
        assert_eq!(clips.len(), 4);
        let c = &clips[1];
        assert_eq!((c.start, c.offset, c.length, c.fade_in, c.fade_out), (1000, 200, 100, 30, 0));
        let c = &clips[2];
        assert_eq!((c.start, c.offset, c.length, c.fade_in, c.fade_out), (1300, 500, 200, 0, 0));
        let c = &clips[3];
        assert_eq!((c.start, c.offset, c.length, c.fade_out, c.gain), (1900, 1100, 60, 40, 0.5));
        // nothing to cut: the whole clip, or no piece
        let whole = clips[0].length;
        assert!(split_clip(&mut clips, 0, vec![Span { from: 0, to: whole }]).is_empty());
        assert!(split_clip(&mut clips, 1, Vec::new()).is_empty());
        assert_eq!(clips.len(), 4);
    }
}
