//! Port of `RackRenderer::planPieces` from `src/core/RackRenderer.cpp`: the batching decision of `process()`, made
//! without rendering. It walks a block exactly as `process()` does and cuts it into pieces at the export block, FL's
//! automation change ranges, scheduled events and FL cuts; it then refuses a plan that is not worth batching.
//!
//! The renderer's live state (its FL tick tables, event lanes and cut helpers) stays the engine's, behind
//! [`PieceContext`]. The arithmetic of the plan - the piece boundaries, `pieceStart` carried from one block to the
//! next, the refusal rules (at most 8 pieces; with live controllers at least 3, none continuing) - is here.

/// `RackRenderer::maxPieces`.
pub const MAX_PIECES: usize = 8;
/// An export's piece length and block.
const PIECE: i64 = 128;
const EXPORT_BLOCK: i64 = 512;

/// What the planner reads from the renderer and its rack state.
pub trait PieceContext {
    /// The prepared maximum block (`RackRenderer::blockCapacity`, at least 64).
    fn block_capacity(&self) -> i32;
    /// The block's first sample in the export grid.
    fn grid_sample(&self) -> i64;
    /// `state.flTick` (only read on the grid).
    fn fl_tick(&self) -> f64;
    /// Whether LYNX runs FL's automation timing (`flTicksGrid()`).
    fn fl_ticks_grid(&self) -> bool;
    /// Scheduled event lanes in the state.
    fn event_lanes(&self) -> usize;
    /// The FL change ranges of the state (`flAutomationCuts()`), 0 when it has none.
    fn fl_cuts(&self) -> usize;
    /// Whether a sample position is inside an FL change range (`flInRange`).
    fn fl_in_range(&self, tick: f64, from: i64, tps: f64) -> bool;
    /// Whether an FL tick starts at this sample position (`flCutStartsAt`).
    fn fl_cut_starts_at(&self, tick: f64, pos: i64, tps: f64, cuts: usize) -> bool;
    /// Ticks from here to the next scheduled event (`ticksToNextEvent`).
    fn ticks_to_next_event(&self, tick: f64) -> f64;
    /// Samples to the next FL cut (`samplesToFlCut`), the block when none cuts it.
    fn samples_to_fl_cut(&self, tick: f64, grid_pos: i64, tps: f64, cuts: usize) -> i32;
}

/// One serial piece of a batched block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Piece {
    /// Samples in this piece.
    pub samples: i32,
    /// Where it starts in the block.
    pub offset: i32,
    /// The tick of its first sample.
    pub start_tick: f64,
    /// It goes on from the piece before (skips the automation prelude in a live round).
    pub continuing: bool,
    /// Its position in the export grid, -1 when not on the grid.
    pub grid_pos: i64,
}

/// Why the plan was refused after it was walked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceRefusal {
    /// More than [`MAX_PIECES`] pieces: batching them costs more than it saves.
    TooManyPieces,
    /// With live controllers a later piece goes on from the one before: its placeholder would stay.
    LiveContinuingPiece,
}

/// The planner's answer. `piece_start` is carried into the next block (the C++ `pieceStart` member), restored on a
/// refusal.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PiecePlan {
    pub accepted: bool,
    pub refusal: Option<PieceRefusal>,
    pub piece_start: i64,
    pub pieces: Vec<Piece>,
}

/// The `planPieces` walk. `piece_start` is the renderer's carried value at the block's start.
#[allow(clippy::too_many_arguments)]
pub fn plan_pieces(
    ctx: &dyn PieceContext,
    playing: bool,
    start_tick: f64,
    num_samples: i32,
    tps: f64,
    chunk: i32,
    grid: bool,
    live_batch: bool,
    piece_start_in: i64,
) -> PiecePlan {
    let fl_t = if grid { ctx.fl_tick() } else { 0.0 };
    let fl_cuts = if fl_t > 0.0 { ctx.fl_cuts() } else { 0 };
    let before = piece_start_in;
    let mut piece_start = piece_start_in;
    let mut pieces: Vec<Piece> = Vec::new();
    let mut done = 0i32;

    while done < num_samples {
        if pieces.len() == MAX_PIECES {
            return PiecePlan {
                accepted: false,
                refusal: Some(PieceRefusal::TooManyPieces),
                piece_start: before,
                pieces: Vec::new(),
            };
        }
        let mut n = chunk.min(num_samples - done);
        let mut continuing = false;
        let pos = ctx.grid_sample() + done as i64;
        if grid {
            let block_end = (pos / EXPORT_BLOCK + 1) * EXPORT_BLOCK;
            // with FL's timing, a piece that starts in an FL change range runs to the next FL cut, not 128 samples
            let piece_length = |from: i64| {
                let tick = start_tick + (from - ctx.grid_sample()) as f64 * tps;
                if fl_cuts != 0 && ctx.fl_ticks_grid() && ctx.fl_in_range(tick, from, tps) {
                    EXPORT_BLOCK
                } else {
                    PIECE
                }
            };
            let mut piece_end = (piece_start + piece_length(piece_start)).min(block_end);
            if pos >= piece_end {
                piece_start = pos;
                piece_end = (pos + piece_length(pos)).min(block_end);
            }
            continuing = pos > piece_start;
            // a block that starts on the first sample of an FL tick where a value changes starts a piece
            if continuing && fl_cuts != 0 && ctx.fl_cut_starts_at(start_tick + done as f64 * tps, pos, tps, fl_cuts) {
                piece_start = pos;
                piece_end = (pos + piece_length(pos)).min(block_end);
                continuing = false;
            }
            n = ctx.block_capacity().min(num_samples - done).min((piece_end - pos) as i32);
        }
        let mut at_event = false;
        if playing && ctx.event_lanes() > 0 && tps > 0.0 {
            let ahead = ctx.ticks_to_next_event(start_tick + done as f64 * tps);
            if ahead < n as f64 * tps {
                n = 1.max((ahead / tps - 1.0e-9).ceil() as i32);
                at_event = true;
            }
        }
        if fl_cuts != 0 {
            let b = ctx.samples_to_fl_cut(start_tick + done as f64 * tps, if grid { pos } else { -1 }, tps, fl_cuts);
            if b < n {
                n = b;
                at_event = true;
            }
        }
        debug_assert!(n > 0, "a piece must advance the block");
        pieces.push(Piece {
            samples: n,
            offset: done,
            start_tick: start_tick + done as f64 * tps,
            continuing,
            grid_pos: if grid { pos } else { -1 },
        });
        done += n;
        if grid && at_event {
            piece_start = pos + n as i64;
        }
    }

    // one piece: one round either way
    if pieces.len() < 2 {
        return PiecePlan { accepted: false, refusal: None, piece_start: before, pieces: Vec::new() };
    }
    // with live controllers a block costs two rounds: two pieces cost no more piece by piece
    if live_batch && pieces.len() < 3 {
        return PiecePlan { accepted: false, refusal: None, piece_start: before, pieces: Vec::new() };
    }
    // a later piece that goes on from the one before skips updateAutomation, it would keep the placeholder
    if live_batch && pieces.iter().skip(1).any(|p| p.continuing) {
        return PiecePlan {
            accepted: false,
            refusal: Some(PieceRefusal::LiveContinuingPiece),
            piece_start: before,
            pieces: Vec::new(),
        };
    }
    PiecePlan { accepted: true, refusal: None, piece_start, pieces }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Fake {
        block_capacity: i32,
        grid_sample: i64,
        fl_tick: f64,
        fl_ticks_grid: bool,
        event_lanes: usize,
        cuts: usize,
        in_range: bool,
        cut_starts_at: bool,
        next_event: f64,
        fl_cut: i32,
    }

    impl PieceContext for Fake {
        fn block_capacity(&self) -> i32 {
            self.block_capacity
        }
        fn grid_sample(&self) -> i64 {
            self.grid_sample
        }
        fn fl_tick(&self) -> f64 {
            self.fl_tick
        }
        fn fl_ticks_grid(&self) -> bool {
            self.fl_ticks_grid
        }
        fn event_lanes(&self) -> usize {
            self.event_lanes
        }
        fn fl_cuts(&self) -> usize {
            self.cuts
        }
        fn fl_in_range(&self, _tick: f64, _from: i64, _tps: f64) -> bool {
            self.in_range
        }
        fn fl_cut_starts_at(&self, _tick: f64, _pos: i64, _tps: f64, _cuts: usize) -> bool {
            self.cut_starts_at
        }
        fn ticks_to_next_event(&self, _tick: f64) -> f64 {
            self.next_event
        }
        fn samples_to_fl_cut(&self, _tick: f64, _grid_pos: i64, _tps: f64, _cuts: usize) -> i32 {
            self.fl_cut
        }
    }

    fn ctx() -> Fake {
        Fake { block_capacity: 512, fl_cut: 512, ..Fake::default() }
    }

    fn spans(plan: &PiecePlan) -> Vec<i32> {
        plan.pieces.iter().map(|p| p.samples).collect()
    }

    #[test]
    fn a_block_is_cut_by_the_chunk_and_a_single_piece_is_not_batched() {
        let plan = plan_pieces(&ctx(), false, 0.0, 256, 1.0, 128, false, false, 0);
        assert!(plan.accepted);
        assert_eq!(spans(&plan), vec![128, 128]);
        assert_eq!(plan.pieces[1].offset, 128);
        assert_eq!(plan.pieces[1].start_tick, 128.0);
        assert!(!plan.pieces[0].continuing && !plan.pieces[1].continuing);
        assert_eq!(plan.pieces[0].grid_pos, -1);

        // one piece: one round either way
        let plan = plan_pieces(&ctx(), false, 0.0, 128, 1.0, 128, false, false, 0);
        assert!(!plan.accepted && plan.refusal.is_none() && plan.pieces.is_empty());
        // an empty block has no pieces
        let plan = plan_pieces(&ctx(), false, 0.0, 0, 1.0, 128, false, false, 0);
        assert!(!plan.accepted && plan.pieces.is_empty());
    }

    #[test]
    fn the_block_capacity_bounds_a_piece() {
        // on the grid a piece is bounded by the prepared block, not the chunk
        let ctx = Fake { block_capacity: 100, ..ctx() };
        let plan = plan_pieces(&ctx, false, 0.0, 200, 1.0, 512, true, false, 0);
        assert!(plan.accepted);
        assert!(plan.pieces.iter().all(|p| p.samples <= 100));
        assert_eq!(plan.pieces.iter().map(|p| p.samples).sum::<i32>(), 200);
        assert_eq!(spans(&plan), vec![100, 28, 72]);
    }

    #[test]
    fn more_than_eight_pieces_is_a_refusal_and_the_carried_start_is_restored() {
        // 9 x 128
        let plan = plan_pieces(&ctx(), false, 0.0, 1152, 1.0, 128, false, false, 0);
        assert!(!plan.accepted);
        assert_eq!(plan.refusal, Some(PieceRefusal::TooManyPieces));
        assert_eq!(plan.piece_start, 0);
        assert!(plan.pieces.is_empty());
        // 8 x 128 is the most
        let plan = plan_pieces(&ctx(), false, 0.0, 1024, 1.0, 128, false, false, 0);
        assert!(plan.accepted);
        assert_eq!(plan.pieces.len(), MAX_PIECES);
        // the carried start comes back on a refusal
        let plan = plan_pieces(&ctx(), false, 0.0, 1152, 1.0, 128, false, false, 77);
        assert_eq!(plan.piece_start, 77);
    }

    #[test]
    fn on_the_grid_a_piece_never_crosses_an_export_block() {
        let ctx = Fake { block_capacity: 512, ..ctx() };
        let plan = plan_pieces(&ctx, false, 0.0, 1024, 1.0, 512, true, false, 0);
        assert!(plan.accepted);
        assert_eq!(spans(&plan), vec![128; 8]);
        let positions: Vec<i64> = plan.pieces.iter().map(|p| p.grid_pos).collect();
        assert_eq!(positions, vec![0, 128, 256, 384, 512, 640, 768, 896]);
        // the ninth would start the next block's walk: refused at 8
        let plan = plan_pieces(&ctx, false, 0.0, 1152, 1.0, 512, true, false, 0);
        assert_eq!(plan.refusal, Some(PieceRefusal::TooManyPieces));
    }

    #[test]
    fn a_piece_started_before_the_block_is_carried_and_cut_at_its_end() {
        // pieceStart 50: the block finishes that piece (128 - 50 = 78... its end is at 178) then starts a new one
        let ctx = Fake { block_capacity: 512, ..ctx() };
        let plan = plan_pieces(&ctx, false, 0.0, 256, 1.0, 512, true, false, 50);
        assert!(plan.accepted);
        assert_eq!(spans(&plan), vec![178, 78]);
        assert!(!plan.pieces[0].continuing); // pos 0 is not past pieceStart 50
        assert!(!plan.pieces[1].continuing); // pos 178 is exactly the new piece's start
        assert_eq!(plan.piece_start, 178);
    }

    #[test]
    fn a_piece_inside_an_fl_change_range_runs_to_the_next_cut() {
        // in range: a piece is an export block long
        let ctx = Fake { fl_tick: 1.0, cuts: 4, fl_ticks_grid: true, in_range: true, ..ctx() };
        let plan = plan_pieces(&ctx, false, 0.0, 768, 1.0, 512, true, false, 0);
        assert!(plan.accepted);
        assert_eq!(spans(&plan), vec![512, 256]);
        // out of range: the 128-sample piece
        let ctx = Fake { in_range: false, ..ctx };
        let plan = plan_pieces(&ctx, false, 0.0, 768, 1.0, 512, true, false, 0);
        assert!(plan.accepted);
        assert_eq!(spans(&plan), vec![128; 6]);
    }

    #[test]
    fn an_event_ends_a_piece_and_the_next_one_starts_after_it() {
        let ctx = Fake { event_lanes: 1, next_event: 100.0, ..ctx() };
        let plan = plan_pieces(&ctx, true, 0.0, 512, 1.0, 512, false, false, 0);
        assert!(plan.accepted);
        assert_eq!(plan.pieces[0].samples, 100);
        assert_eq!(plan.pieces[1].samples, 100);
        // not playing: no event cuts, one piece
        let plan = plan_pieces(&ctx, false, 0.0, 512, 1.0, 512, false, false, 0);
        assert!(!plan.accepted);
    }

    #[test]
    fn an_fl_cut_ends_a_piece() {
        let ctx = Fake { fl_tick: 1.0, cuts: 4, fl_cut: 50, ..ctx() };
        let plan = plan_pieces(&ctx, false, 0.0, 256, 1.0, 512, true, false, 0);
        assert!(plan.accepted);
        assert_eq!(spans(&plan), vec![50, 50, 50, 50, 50, 6]);
        // the shortest cut: one sample pieces, up to the eight the plan holds
        let ctx = Fake { fl_cut: 1, ..ctx };
        let plan = plan_pieces(&ctx, false, 0.0, 8, 1.0, 8, true, false, 0);
        assert!(plan.accepted);
        assert_eq!(spans(&plan), vec![1; 8]);
    }

    #[test]
    fn with_live_controllers_two_pieces_are_not_batched_and_a_continuing_one_refuses() {
        let ctx = Fake { block_capacity: 64, ..ctx() };
        // 2 pieces, the second continuing
        let plan = plan_pieces(&ctx, false, 0.0, 128, 1.0, 64, true, true, 0);
        assert!(!plan.accepted && plan.refusal.is_none());
        // 3 pieces, the second continuing
        let plan = plan_pieces(&ctx, false, 0.0, 192, 1.0, 64, true, true, 0);
        assert!(!plan.accepted);
        assert_eq!(plan.refusal, Some(PieceRefusal::LiveContinuingPiece));
        // without live controllers the same block batches
        let plan = plan_pieces(&ctx, false, 0.0, 192, 1.0, 64, true, false, 0);
        assert!(plan.accepted);
        assert_eq!(spans(&plan), vec![64, 64, 64]);
        assert!(plan.pieces[1].continuing && !plan.pieces[2].continuing);
    }
}
