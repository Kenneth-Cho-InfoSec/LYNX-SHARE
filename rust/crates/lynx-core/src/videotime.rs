//! Video time for the video tracks and ADR: exact frame rates (rationals), SMPTE timecode with and
//! without drop frame, typed-timecode parsing, and the frame a time falls on.
//! Port of `src/core/VideoTime.cpp`.

// A frame rate as a fraction (frames per second = num / den) and whether its timecode drops frame
// numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    pub num: i32,
    pub den: i32,
    pub drop: bool,
}

impl Rate {
    pub fn fps(&self) -> f64 {
        self.num as f64 / self.den as f64
    }

    // 30 for 29.97, 24 for 23.976
    pub fn nominal(&self) -> i32 {
        (self.num + self.den / 2) / self.den
    }
}

pub const RATE_COUNT: usize = 11;

const RATES: [Rate; RATE_COUNT] = [
    Rate { num: 24000, den: 1001, drop: false },
    Rate { num: 24, den: 1, drop: false },
    Rate { num: 25, den: 1, drop: false },
    Rate { num: 30000, den: 1001, drop: true },
    Rate { num: 30000, den: 1001, drop: false },
    Rate { num: 30, den: 1, drop: false },
    Rate { num: 48, den: 1, drop: false },
    Rate { num: 50, den: 1, drop: false },
    Rate { num: 60000, den: 1001, drop: true },
    Rate { num: 60000, den: 1001, drop: false },
    Rate { num: 60, den: 1, drop: false },
];

const IDS: [&str; RATE_COUNT] =
    ["23976", "24", "25", "2997df", "2997", "30", "48", "50", "5994df", "5994", "60"];

fn drops(r: &Rate) -> bool {
    r.drop && r.den == 1001 && (r.nominal() == 30 || r.nominal() == 60)
}

fn dropped_per_minute(r: &Rate) -> i64 {
    if r.nominal() == 60 {
        4
    } else {
        2
    }
}

pub fn rate_at(index: i32) -> Rate {
    let i = if index < 0 {
        0
    } else if index as usize >= RATE_COUNT {
        RATE_COUNT as i32 - 1
    } else {
        index
    };
    RATES[i as usize]
}

pub fn index_of(r: &Rate) -> i32 {
    for i in 0..RATE_COUNT {
        if RATES[i] == *r {
            return i as i32;
        }
    }
    -1
}

pub fn rate_name(r: &Rate) -> String {
    let mut s = if r.den == 1 {
        format!("{} fps", r.num)
    } else if r.den == 1001 && r.nominal() == 24 {
        "23.976 fps".to_string()
    } else {
        format!("{:.2} fps", (r.fps() * 100.0).floor() / 100.0)
    };
    if drops(r) {
        s += " drop frame";
    }
    s
}

pub fn rate_id(r: &Rate) -> String {
    let i = index_of(r);
    if i >= 0 {
        return IDS[i as usize].to_string();
    }
    format!("{}/{}{}", r.num, r.den, if r.drop { "df" } else { "" })
}

// C atoi: leading whitespace, optional sign, then digits.
fn atoi_prefix(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    let mut sign = 1i64;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        if b[i] == b'-' {
            sign = -1;
        }
        i += 1;
    }
    let mut v = 0i64;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v * 10 + (b[i] - b'0') as i64;
        i += 1;
    }
    (sign * v) as i32
}

pub fn rate_from_id(id: &str) -> Option<Rate> {
    for i in 0..RATE_COUNT {
        if id == IDS[i] {
            return Some(RATES[i]);
        }
    }
    let slash = id.find('/')?;
    let mut r = Rate { num: 0, den: 0, drop: false };
    r.num = atoi_prefix(&id[..slash]);
    r.den = atoi_prefix(&id[slash + 1..]);
    r.drop = id.len() > 2 && &id[id.len() - 2..] == "df";
    if r.num <= 0 || r.den <= 0 || r.fps() < 1.0 || r.fps() > 1000.0 {
        return None;
    }
    Some(r)
}

pub fn nearest_rate(fps: f64) -> Option<Rate> {
    if !(fps >= 1.0) {
        return None;
    }
    let mut best: Option<Rate> = None;
    let mut err = 1e9;
    for r in RATES {
        if r.drop {
            continue; // a file's rate says nothing about how its timecode is labelled
        }
        let e = (r.fps() - fps).abs();
        if e < err {
            err = e;
            best = Some(r);
        }
    }
    if err > 0.01 * fps {
        // an unlisted rate (12.5, 120 …): keep it as it is (rounded to a millesimal fraction)
        return Some(Rate { num: (fps * 1000.0).round() as i32, den: 1000, drop: false });
    }
    best
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timecode {
    pub hours: i32,
    pub minutes: i32,
    pub seconds: i32,
    pub frames: i32,
    pub negative: bool,
}

pub fn to_timecode(frame: i64, r: &Rate) -> Timecode {
    let mut tc = Timecode::default();
    let mut frame = frame;
    if frame < 0 {
        tc.negative = true;
        frame = -frame;
    }
    let nominal = std::cmp::max(1, r.nominal()) as i64;
    if drops(r) {
        let d = dropped_per_minute(r);
        let per_ten = nominal * 600 - d * 9;
        let per_minute = nominal * 60 - d;
        let tens = frame / per_ten;
        let rest = frame % per_ten;
        frame += d * 9 * tens;
        if rest > d {
            frame += d * ((rest - d) / per_minute);
        }
    }
    tc.frames = (frame % nominal) as i32;
    let total = frame / nominal;
    tc.seconds = (total % 60) as i32;
    tc.minutes = (total / 60 % 60) as i32;
    tc.hours = (total / 3600) as i32;
    tc
}

pub fn to_frame(tc: &Timecode, r: &Rate) -> i64 {
    let nominal = std::cmp::max(1, r.nominal()) as i64;
    let total_minutes = tc.hours as i64 * 60 + tc.minutes as i64;
    let mut frame = (total_minutes * 60 + tc.seconds as i64) * nominal + tc.frames as i64;
    if drops(r) {
        frame -= dropped_per_minute(r) * (total_minutes - total_minutes / 10);
    }
    if tc.negative {
        -frame
    } else {
        frame
    }
}

pub fn frame_at(seconds: f64, r: &Rate) -> i64 {
    (seconds * r.num as f64 / r.den as f64 + 1e-6).floor() as i64
}

pub fn frame_start(frame: i64, r: &Rate) -> f64 {
    frame as f64 * r.den as f64 / r.num as f64
}

pub fn format_timecode(tc: &Timecode, r: &Rate) -> String {
    format!(
        "{}{:02}:{:02}:{:02}{}{:02}",
        if tc.negative { "-" } else { "" },
        tc.hours,
        tc.minutes,
        tc.seconds,
        if drops(r) { ';' } else { ':' },
        tc.frames
    )
}

pub fn format_seconds(seconds: f64, r: &Rate) -> String {
    format_timecode(&to_timecode(frame_at(seconds, r), r), r)
}

pub fn parse(typed: &str, r: &Rate) -> Option<Timecode> {
    let mut s = String::new();
    let mut negative = false;
    for c in typed.chars() {
        if !c.is_whitespace() || !s.is_empty() {
            s.push(c);
        }
    }
    while s.ends_with(|c: char| c.is_whitespace()) {
        s.pop();
    }
    if s.starts_with('-') {
        negative = true;
        s.remove(0);
    }
    if s.is_empty() {
        return None;
    }
    let mut fields: Vec<i32> = Vec::new();
    let mut separated = false;
    for c in s.chars() {
        if c == ':' || c == ';' || c == '.' || c == ' ' {
            separated = true;
        } else if !c.is_ascii_digit() {
            return None;
        }
    }
    if separated {
        let mut cur = String::new();
        let bytes: Vec<char> = s.chars().collect();
        for i in 0..=bytes.len() {
            let c = if i < bytes.len() { bytes[i] } else { ':' };
            if c.is_ascii_digit() {
                cur.push(c);
            } else {
                if cur.is_empty() || cur.len() > 4 {
                    return None;
                }
                fields.push(atoi_prefix(&cur));
                cur.clear();
            }
        }
    } else {
        // digits right-aligned: …HHMMSSFF
        let mut s = s;
        if s.len() > 8 {
            return None;
        }
        while s.len() % 2 != 0 {
            s.insert(0, '0');
        }
        let b = s.as_bytes();
        let mut i = 0;
        while i < s.len() {
            fields.push(atoi_prefix(&s[i..i + 2]));
            i += 2;
        }
        let _ = b;
    }
    if fields.is_empty() || fields.len() > 4 {
        return None;
    }
    while fields.len() < 4 {
        fields.insert(0, 0);
    }
    let mut tc = Timecode {
        hours: fields[0],
        minutes: fields[1],
        seconds: fields[2],
        frames: fields[3],
        negative,
    };
    if tc.minutes > 59 || tc.seconds > 59 || tc.frames >= std::cmp::max(1, r.nominal()) {
        return None;
    }
    if drops(r) && tc.seconds == 0 && tc.minutes % 10 != 0 && tc.frames < dropped_per_minute(r) as i32 {
        tc.frames = dropped_per_minute(r) as i32; // a dropped label: the first frame of that minute
    }
    Some(tc)
}

pub fn parse_seconds(typed: &str, r: &Rate) -> Option<f64> {
    let tc = parse(typed, r)?;
    Some(frame_start(to_frame(&tc, r), r))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video174d_rates() {
        assert_eq!(rate_at(0).num, 24000);
        assert_eq!(rate_at(0).den, 1001);
        assert_eq!(rate_at(0).nominal(), 24);
        assert!(rate_at(3).drop && rate_at(3).nominal() == 30 && !rate_at(4).drop);
        for i in 0..RATE_COUNT as i32 {
            assert_eq!(index_of(&rate_at(i)), i);
            assert_eq!(rate_from_id(&rate_id(&rate_at(i))), Some(rate_at(i)));
        }
        assert_eq!(rate_name(&rate_at(3)), "29.97 fps drop frame");
        assert_eq!(rate_name(&rate_at(0)), "23.976 fps");
        assert_eq!(rate_name(&rate_at(2)), "25 fps");
        assert_eq!(rate_name(&rate_at(9)), "59.94 fps");
        // a file's measured rate: the non-drop listed rate
        assert_eq!(nearest_rate(29.97002997), Some(rate_at(4)));
        assert_eq!(nearest_rate(23.976), Some(rate_at(0)));
        assert_eq!(nearest_rate(25.0), Some(rate_at(2)));
        assert_eq!(nearest_rate(12.5).unwrap().fps(), 12.5);
        assert!(nearest_rate(0.0).is_none());
    }

    #[test]
    fn video174d_drop_frame_timecode() {
        let df = rate_at(3);
        let ndf = rate_at(4);
        let df60 = rate_at(8);
        // the minute boundaries: 00:00:59;29 → 00:01:00;02 (labels ;00 and ;01 skipped), but 00:10:00;00 exists
        assert_eq!(format_timecode(&to_timecode(1799, &df), &df), "00:00:59;29");
        assert_eq!(format_timecode(&to_timecode(1800, &df), &df), "00:01:00;02");
        assert_eq!(format_timecode(&to_timecode(17982, &df), &df), "00:10:00;00");
        assert_eq!(format_timecode(&to_timecode(17981, &df), &df), "00:09:59;29");
        // one hour of 29.97 DF = 107892 frames = 01:00:00;00 (drop frame keeps the clock)
        assert_eq!(format_timecode(&to_timecode(107892, &df), &df), "01:00:00;00");
        assert_eq!(format_timecode(&to_timecode(107892, &ndf), &ndf), "00:59:56:12");
        // 59.94 DF drops four labels
        assert_eq!(format_timecode(&to_timecode(3600, &df60), &df60), "00:01:00;04");
        // round trip over many frames
        let mut ok = true;
        let mut f = 0i64;
        while f < 200000 {
            for r in [df, ndf, df60, rate_at(2), rate_at(0)] {
                ok = ok && to_frame(&to_timecode(f, &r), &r) == f;
            }
            f += 7;
        }
        assert!(ok);
        // frame boundaries: k / fps is frame k
        assert_eq!(frame_at(frame_start(12345, &ndf), &ndf), 12345);
        assert_eq!(frame_at(frame_start(12345, &ndf) - 1e-4, &ndf), 12344);
        assert_eq!(format_seconds(-1.0, &rate_at(2)), "-00:00:01:00");
    }

    #[test]
    fn video174d_timecode_parse() {
        let r25 = rate_at(2);
        let df = rate_at(3);
        assert_eq!(parse("01:02:03:04", &r25), Some(Timecode { hours: 1, minutes: 2, seconds: 3, frames: 4, negative: false }));
        assert_eq!(parse("1:2:3:4", &r25), Some(Timecode { hours: 1, minutes: 2, seconds: 3, frames: 4, negative: false }));
        assert_eq!(parse("1020304", &r25), Some(Timecode { hours: 1, minutes: 2, seconds: 3, frames: 4, negative: false }));
        assert_eq!(parse("3:04", &r25), Some(Timecode { hours: 0, minutes: 0, seconds: 3, frames: 4, negative: false }));
        assert_eq!(parse(" 10.00.00.00 ", &r25), Some(Timecode { hours: 10, minutes: 0, seconds: 0, frames: 0, negative: false }));
        assert!(parse("00:00:00:25", &r25).is_none()); // 25 fps: frames 0…24
        assert!(parse("00:61:00:00", &r25).is_none());
        assert!(parse("1:2:x", &r25).is_none());
        assert!(parse("", &r25).is_none());
        // a dropped label goes to the minute's first frame
        assert_eq!(parse("00:01:00;00", &df), Some(Timecode { hours: 0, minutes: 1, seconds: 0, frames: 2, negative: false }));
        let s = parse_seconds("00:00:01:00", &r25).unwrap();
        assert!((s - 1.0).abs() < 1e-9);
        let h = parse_seconds("01:00:00;00", &df).unwrap();
        assert!((h - 107892.0 * 1001.0 / 30000.0).abs() < 1e-9);
    }
}
