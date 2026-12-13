//! SMPTE time code labels for the toolbar's time display.
//! Port of `src/core/Timecode.h`.

#[derive(Clone, Copy, Debug)]
pub struct Rate {
    pub name: &'static str,
    pub fps: f64,      // real frames per second
    pub nominal: i32,  // frames counted per labelled second
    pub drop_frame: bool,
}

pub const RATES: [Rate; 13] = [
    Rate { name: "23.976", fps: 24000.0 / 1001.0, nominal: 24, drop_frame: false },
    Rate { name: "24", fps: 24.0, nominal: 24, drop_frame: false },
    Rate { name: "25", fps: 25.0, nominal: 25, drop_frame: false },
    Rate { name: "29.97 drop", fps: 30000.0 / 1001.0, nominal: 30, drop_frame: true },
    Rate { name: "29.97 non-drop", fps: 30000.0 / 1001.0, nominal: 30, drop_frame: false },
    Rate { name: "30", fps: 30.0, nominal: 30, drop_frame: false },
    Rate { name: "48", fps: 48.0, nominal: 48, drop_frame: false },
    Rate { name: "50", fps: 50.0, nominal: 50, drop_frame: false },
    Rate { name: "59.94 drop", fps: 60000.0 / 1001.0, nominal: 60, drop_frame: true },
    Rate { name: "59.94 non-drop", fps: 60000.0 / 1001.0, nominal: 60, drop_frame: false },
    Rate { name: "60", fps: 60.0, nominal: 60, drop_frame: false },
    Rate { name: "72", fps: 72.0, nominal: 72, drop_frame: false },
    // FL's 13th rate, "SMPTE 120 fps"; appended, so the indexes above stay
    Rate { name: "120", fps: 120.0, nominal: 120, drop_frame: false },
];
pub const RATE_COUNT: usize = RATES.len();

fn rate_or_default(rate_index: i32) -> &'static Rate {
    if rate_index < 0 || rate_index as usize >= RATE_COUNT {
        &RATES[1]
    } else {
        &RATES[rate_index as usize]
    }
}

// FL's words in its time display menu.
pub fn menu_label(rate_index: i32) -> String {
    let rate = rate_or_default(rate_index);
    let name = rate.name;
    let Some(space) = name.find(' ') else {
        return format!("SMPTE {name} fps");
    };
    let number = &name[..space];
    if rate.drop_frame {
        format!("SMPTE {number} fps (drop)")
    } else {
        format!("SMPTE {number} (non-drop)")
    }
}

// The label of the frame count `frames` (from zero): hours, minutes, seconds, frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Label {
    pub hours: i32,
    pub minutes: i32,
    pub seconds: i32,
    pub frames: i32,
}

pub fn label(frames: i64, rate: &Rate) -> Label {
    let mut frames = frames.max(0);
    let n = rate.nominal as i64;
    if rate.drop_frame {
        let drop = n / 15; // 2 at 29.97, 4 at 59.94
        let per_minute = n * 60 - drop; // 1798 / 3596 frames in a dropped minute
        let per_ten = n * 600 - 9 * drop; // 17982 / 35964 frames in ten minutes
        let tens = frames / per_ten;
        let rest = frames % per_ten;
        frames += 9 * drop * tens + if rest > drop { drop * ((rest - drop) / per_minute) } else { 0 };
    }
    let mut l = Label::default();
    l.frames = (frames % n) as i32;
    let seconds_total = frames / n;
    l.seconds = (seconds_total % 60) as i32;
    l.minutes = (seconds_total / 60 % 60) as i32;
    l.hours = (seconds_total / 3600) as i32;
    l
}

pub fn frames_at(seconds: f64, rate: &Rate) -> i64 {
    (seconds.max(0.0) * rate.fps + 1e-9).floor() as i64
}

// "01:02:03:04" (drop frame: "01:02:03;04").
pub fn format(seconds: f64, rate_index: i32) -> String {
    let rate = rate_or_default(rate_index);
    let l = label(frames_at(seconds, rate), rate);
    format!(
        "{:02}:{:02}:{:02}{}{:02}",
        l.hours,
        l.minutes,
        l.seconds,
        if rate.drop_frame { ';' } else { ':' },
        l.frames
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smpte_timecode_labels() {
        assert_eq!(format(0.0, 5), "00:00:00:00");
        assert_eq!(format(3723.5, 2), "01:02:03:12"); // 25 fps: half a second = frame 12
        assert_eq!(format(1.0, 1), "00:00:01:00");
        // 29.97 drop frame (index 3)
        let mut l = label(1800, &RATES[3]);
        assert!(l.minutes == 1 && l.seconds == 0 && l.frames == 2);
        l = label(17982, &RATES[3]); // ten minutes: no skip at minute 10
        assert!(l.minutes == 10 && l.seconds == 0 && l.frames == 0);
        l = label(1799, &RATES[3]);
        assert!(l.minutes == 0 && l.seconds == 59 && l.frames == 29);
        // one real hour of 29.97 drop frame reads 01:00:00;00 (that is the point of drop frame)
        assert_eq!(format(3600.0, 3), "01:00:00;00");
        // non-drop 29.97 runs slow: an hour reads 00:59:56:12
        assert_eq!(format(3600.0, 4), "00:59:56:12");
        // 59.94 drop: 4 frames skipped
        l = label(3600, &RATES[8]);
        assert!(l.minutes == 1 && l.frames == 4);
        assert!(format(1.0, 3).contains(';'));
    }

    #[test]
    fn rea190ta_smpte_rates_with_fl_words() {
        assert_eq!(RATE_COUNT, 13);
        assert_eq!(RATES[5].name, "30");
        assert_eq!(RATES[11].name, "72"); // (the saved / old indexes stay)
        assert_eq!(menu_label(12), "SMPTE 120 fps");
        assert!(RATES[12].nominal == 120 && !RATES[12].drop_frame);
        assert_eq!(menu_label(0), "SMPTE 23.976 fps");
        assert_eq!(menu_label(3), "SMPTE 29.97 fps (drop)");
        assert_eq!(menu_label(4), "SMPTE 29.97 (non-drop)");
        assert_eq!(menu_label(8), "SMPTE 59.94 fps (drop)");
        assert_eq!(menu_label(9), "SMPTE 59.94 (non-drop)");
        assert_eq!(format(3600.0, 12), "01:00:00:00");
        assert_eq!(format(0.5, 12), "00:00:00:60");
    }
}
