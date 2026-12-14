//! Oracle for `RenderAhead190gqTests.inc` (`render_ahead_plans_blocks_as_the_callback_does`).
//! The expected numbers are read out of the C++ CHECK lines, never copied.
//!
//! Translated: the sub-block plan while playing (loop wrap, song end, pattern mode, a marker jump
//! and a pending quantized jump).
//! Not translated: the partition and bit-exactness cases, which need a built RackState and renderer.

use lynx_core::song::markerplan::{JumpKind, MarkerPlan};
use lynx_engine::render_ahead::renderahead::{TransportModel, plan_sub_block, transport_tps};
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn source() -> String {
    let path = repo_root().join("tests/RenderAhead190gqTests.inc");
    std::fs::read_to_string(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()))
}

/// The right-hand side of `<key> ==` on the first CHECK line that has it, until `&&` or `;`.
fn rhs<'a>(src: &'a str, key: &str) -> &'a str {
    let needle = format!("{key} ==");
    for line in src.lines() {
        let Some(at) = line.find(&needle) else { continue };
        let rest = &line[at + needle.len()..];
        let end = rest.find(['&', ';']).unwrap_or(rest.len());
        return rest[..end].trim().trim_end_matches(')');
    }
    panic!("{key} is not checked in the C++ source")
}

/// A number, `tps`, and + - * / (the only expressions the plan's CHECK lines use).
fn eval(text: &str, tps: f64) -> f64 {
    text.split('+')
        .map(|term| {
            term.split('*')
                .map(|factor| match factor.trim() {
                    "tps" => tps,
                    other => other.trim().parse::<f64>().unwrap_or_else(|_| panic!("cannot read {other:?}")),
                })
                .product::<f64>()
        })
        .sum()
}

fn want(src: &str, key: &str, tps: f64) -> f64 {
    eval(rhs(src, key), tps)
}

#[test]
fn render_ahead_plan_matches_the_cpp_callback() {
    let src = source();
    let tps = transport_tps(120.0, 44100.0);
    let mut m = TransportModel::new();
    m.sample_rate = 44100.0;
    m.device_block = 64;
    m.song_mode = true;
    m.loop_start = 960.0;
    m.loop_end = 1920.0;

    // inside the loop: one sub-block of the whole device block
    let a = plan_sub_block(&m, 1000.0, 0, tps);
    assert_eq!(a.start, want(&src, "a.start", tps));
    assert_eq!(a.samples, want(&src, "a.samples", tps) as i32);
    assert_eq!(a.next, want(&src, "a.next", tps));
    assert!(src.lines().any(|l| l.contains("! a.last")) && !a.last);

    // the loop's end inside the block: split there, the position back to the loop's start
    let before = 1920.0 - 10.5 * tps;
    let b = plan_sub_block(&m, before, 0, tps);
    assert_eq!(b.samples, want(&src, "b.samples", tps) as i32);
    assert_eq!(b.next, want(&src, "b.next", tps));
    let c = plan_sub_block(&m, b.next, b.samples, tps);
    assert_eq!(c.start, want(&src, "c.start", tps));
    assert_eq!(c.samples, want(&src, "c.samples", tps) as i32);

    // already past the end (a seek there): wrapped first
    let d = plan_sub_block(&m, 1925.0, 0, tps);
    assert_eq!(d.start, want(&src, "d.start", tps));
    assert_eq!(d.samples, want(&src, "d.samples", tps) as i32);

    // no loop region: the song's end
    m.loop_start = 0.0;
    m.loop_end = 0.0;
    m.song_end = 3840.0;
    let e = plan_sub_block(&m, 3840.0 - 5.2 * tps, 0, tps);
    assert_eq!(e.samples, want(&src, "e.samples", tps) as i32);
    assert_eq!(e.next, want(&src, "e.next", tps));

    // Pattern mode: the position runs on
    m.song_mode = false;
    let f = plan_sub_block(&m, 5000.0, 0, tps);
    assert_eq!(f.samples, want(&src, "f.samples", tps) as i32);
    assert_eq!(f.next, want(&src, "f.next", tps));

    // a marker jump inside the block: nothing after it is foreseen
    m.song_mode = true;
    let mut plan = MarkerPlan::default();
    plan.count = 1;
    plan.jumps[0] = lynx_core::song::markerplan::MarkerJump { at: 3000, kind: JumpKind::Jump, to: 100 };
    m.markers = Some(plan);
    m.song_end = 0.0;
    let g = plan_sub_block(&m, 3000.0 - 20.2 * tps, 0, tps);
    assert_eq!(g.samples, want(&src, "g.samples", tps) as i32);
    assert!(g.last, "a marker jump ends the foresight");

    // the user's quantized jump waiting: the same
    m.markers = Some(MarkerPlan::default());
    m.pending_at = 2000.0;
    let h = plan_sub_block(&m, 2000.0 - 3.5 * tps, 0, tps);
    assert_eq!(h.samples, want(&src, "h.samples", tps) as i32);
    assert!(h.last, "a pending jump ends the foresight");
}
