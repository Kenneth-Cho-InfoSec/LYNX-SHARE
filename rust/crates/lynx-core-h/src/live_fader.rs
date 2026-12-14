//! Ableton Live 12.4's mixer fader law: a set stores linear gains, but Live moves an envelope
//! along the fader's travel (its "position" 0…1), not in gain.
//!
//! Above position 0.4 the fader is linear in dB: `dB = 40·p − 34`. Below it a measured table
//! (every [`STEP`]) applies. A send is the same fader 6 dB lower.
//!
//! Port of `core/LiveFader.h`.

/// The table's position spacing.
pub const STEP: f64 = 0.0125;

/// dB at position `k·STEP`, k = 0 … 32 (position 0 is −inf in Live; −70 dB here is only the
/// inverse's end).
pub const LOW_TABLE: [f64; 33] = [
    -70.0, -65.49, -62.06, -59.473, -57.14, -54.915, -52.737, -50.613, -48.559, -46.581, -44.644,
    -42.774, -40.982, -39.225, -37.553, -35.943, -34.374, -32.895, -31.46, -30.089, -28.796, -27.544,
    -26.366, -25.251, -24.193, -23.202, -22.271, -21.404, -20.599, -19.857, -19.176, -18.558, -18.0,
];

/// A send's fader sits 6 dB below the volume fader.
pub const SEND_OFFSET_DB: f64 = 6.0;

/// The volume fader's gain in dB at position `p` (−inf at 0).
pub fn volume_db(p: f64) -> f64 {
    if p >= 0.4 {
        return 40.0 * p.min(1.0) - 34.0;
    }
    if p <= 0.0 {
        return f64::NEG_INFINITY;
    }
    let x = p / STEP;
    let k = 31.min(x as i32) as usize;
    LOW_TABLE[k] + (LOW_TABLE[k + 1] - LOW_TABLE[k]) * (x - k as f64)
}

/// The position of the volume fader that gives `db` (0 at −70 dB and below, 1 at +6 dB and above).
pub fn volume_position(db: f64) -> f64 {
    if !(db > -70.0) {
        return 0.0;
    }
    if db >= -18.0 {
        return 1.0_f64.min((db + 34.0) / 40.0);
    }
    let mut k = 0usize;
    while k < 31 && LOW_TABLE[k + 1] < db {
        k += 1;
    }
    (k as f64 + (db - LOW_TABLE[k]) / (LOW_TABLE[k + 1] - LOW_TABLE[k])) * STEP
}

/// A stored gain ↔ its position, for the track volume (`send` false) or a send (`send` true).
pub fn position_of_gain(gain: f64, send: bool) -> f64 {
    if !(gain > 0.000316228 * 1.0001) {
        return 0.0;
    }
    volume_position(20.0 * gain.log10() + if send { SEND_OFFSET_DB } else { 0.0 })
}

pub fn gain_at(p: f64, send: bool) -> f64 {
    if p <= 0.0 {
        return 0.0;
    }
    10.0_f64.powf((volume_db(p) - if send { SEND_OFFSET_DB } else { 0.0 }) / 20.0)
}
