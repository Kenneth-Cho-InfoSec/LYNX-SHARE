//! Port of the pure-logic part of `src/core/FormulaController.{h,cpp}`: FL's formula
//! expression language (compiler + evaluator), `seededRand` / `tension` / `fold` /
//! `warp`, and the saved state (`parseState` / `writeState` / `formulaOf`).
//! The audio effect wrapper (clock, mouse globals) stays host-side; its output law
//! is [`effect_output`].

const EPS: f64 = 1e-30; // tolerance of =, <>, >= and <= in FL's compiler
const PI: f64 = 3.14159265358979323846;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Num,
    VarA,
    VarB,
    VarC,
    SongTime,
    GetTempo,
    TimeMs,
    Date,
    MouseX,
    MouseY,
    Rand,
    Neg,
    Factorial,
    Percent,
    Power,
    Mul,
    Divide,
    IDiv,
    IMod,
    FMod,
    Add,
    Sub,
    Gt,
    Ge,
    Le,
    Lt,
    Ne,
    Eq,
    LNot,
    LOr,
    LAnd,
    LXor,
    Shr,
    Shl,
    FExp,
    FIf,
    FSqr,
    FSqrt,
    FAbs,
    FRound,
    FTrunc,
    FFloor,
    FCeil,
    FLn,
    FLog10,
    FLogN,
    FIntPower,
    FMax,
    FMin,
    FSin,
    FCos,
    FTan,
    FArcSin,
    FArcCos,
    FArcTan2,
    FSinh,
    FCosh,
    FTanh,
    FArcSinh,
    FArcCosh,
    FArcTanh,
    FDegToRad,
    FRadToDeg,
    FInter,
    FInterNoSwap,
    FFold,
    FWarp,
    FMap,
    FSeededRand,
    FInt,
    FFrac,
    FIfE,
    FIfL,
    FIfG,
    FIfLE,
    FIfGE,
    FCase,
    FSum,
    FLog2,
    FCot,
    FArcTan,
    FSec,
    FCoSec,
    FTension,
}

fn function_op(word: &str) -> Option<(Op, usize)> {
    Some(match word {
        "exp" => (Op::FExp, 1),
        "if" => (Op::FIf, 3),
        "sqr" => (Op::FSqr, 1),
        "sqrt" => (Op::FSqrt, 1),
        "abs" => (Op::FAbs, 1),
        "round" => (Op::FRound, 1),
        "trunc" => (Op::FTrunc, 1),
        "floor" => (Op::FFloor, 1),
        "ceil" => (Op::FCeil, 1),
        "ln" => (Op::FLn, 1),
        "log10" => (Op::FLog10, 1),
        "logn" => (Op::FLogN, 2),
        "power" | "pow" => (Op::Power, 2),
        "intpower" => (Op::FIntPower, 2),
        "max" => (Op::FMax, 2),
        "min" => (Op::FMin, 2),
        "sin" => (Op::FSin, 1),
        "cos" => (Op::FCos, 1),
        "tan" | "tg" => (Op::FTan, 1),
        "arcsin" => (Op::FArcSin, 1),
        "arccos" => (Op::FArcCos, 1),
        "arctan2" | "atan2" => (Op::FArcTan2, 2),
        "sinh" => (Op::FSinh, 1),
        "cosh" => (Op::FCosh, 1),
        "tanh" => (Op::FTanh, 1),
        "arcsinh" => (Op::FArcSinh, 1),
        "arccosh" => (Op::FArcCosh, 1),
        "arctanh" => (Op::FArcTanh, 1),
        "degtorad" => (Op::FDegToRad, 1),
        "radtodeg" => (Op::FRadToDeg, 1),
        "arctg" => (Op::FArcTan, 1),
        "inter" => (Op::FInter, 3),
        "internoswap" => (Op::FInterNoSwap, 3),
        "fold" => (Op::FFold, 1),
        "warp" => (Op::FWarp, 2),
        "map" => (Op::FMap, 3),
        "seededrand" => (Op::FSeededRand, 1),
        "int" => (Op::FInt, 1),
        "frac" => (Op::FFrac, 1),
        "ife" => (Op::FIfE, 2),
        "ifl" => (Op::FIfL, 2),
        "ifg" => (Op::FIfG, 2),
        "ifle" => (Op::FIfLE, 2),
        "ifge" => (Op::FIfGE, 2),
        "case" => (Op::FCase, 3),
        "sum" => (Op::FSum, 2),
        "neg" => (Op::Neg, 1),
        "log2" => (Op::FLog2, 1),
        "ctg" => (Op::FCot, 1),
        "sec" => (Op::FSec, 1),
        "cosec" => (Op::FCoSec, 1),
        "tension" => (Op::FTension, 2),
        _ => return None,
    })
}

fn value_op(word: &str) -> Option<Op> {
    Some(match word {
        "a" => Op::VarA,
        "b" => Op::VarB,
        "c" => Op::VarC,
        "songtime" => Op::SongTime,
        "gettempo" => Op::GetTempo,
        "time" => Op::TimeMs,
        "date" => Op::Date,
        "mousex" => Op::MouseX,
        "mousey" => Op::MouseY,
        "rand" => Op::Rand,
        _ => return None,
    })
}

fn factorial_of(mut x: f64) -> f64 {
    let mut r = 1.0;
    let mut guard = 0;
    while x > 1.1 && guard < 200 {
        r *= x;
        x -= 1.0;
        guard += 1;
    }
    if x > 1.1 {
        f64::INFINITY
    } else {
        r
    }
}

fn round_int(v: f64) -> i64 {
    let r = round_half_even(v);
    if r.is_finite() && r.abs() < 9.0e18 {
        r as i64
    } else {
        0
    }
}

/// The banker's rounding of FL's compiler (0.5 -> 0, 1.5 -> 2).
pub fn round_half_even(v: f64) -> f64 {
    v.round_ties_even()
}

/// FL's SeededRand: the "psdes" hash of the value's 64 bits, as a float in [0, 1).
pub fn seeded_rand(seed: f64) -> f32 {
    const C1: [u32; 4] = [0xbaa9_6887, 0x1e17_d32c, 0x03bc_dc3c, 0x0f33_d1b2];
    const C2: [u32; 4] = [0x4b0f_3b58, 0xe874_f0c3, 0x6955_c5a6, 0x55a7_ca46];
    let bits = seed.to_bits();
    let mut low = bits as u32;
    let mut high = (bits >> 32) as u32;
    for i in 0..4 {
        let swap = low;
        let x = low ^ C1[i];
        let lo = x & 0xffff;
        let hi = x >> 16;
        let y = lo.wrapping_mul(lo).wrapping_add(!(hi.wrapping_mul(hi)));
        // C++ precedence: high ^ (rot(y) ^ c2) + lo*hi  ==  high ^ (((rot(y) ^ c2) + lo*hi))
        low = high ^ (((y >> 16) | (y << 16)) ^ C2[i]).wrapping_add(lo.wrapping_mul(hi));
        high = swap;
    }
    let mantissa = (low & 0x7f_ffff) | 0x3f80_0000;
    f32::from_bits(mantissa) - 1.0
}

/// FL's Tension(value, rate); the plugin computes in single precision.
pub fn tension(value: f64, rate: f64) -> f64 {
    if rate == 0.0 {
        return value;
    }
    if rate < 0.0 {
        let s = -rate;
        let g = (((s as f32) + 1.0f32) as f64).ln();
        let e = (((value as f32) as f64) * g).exp();
        return ((e - 1.0) as f32 as f64) / s;
    }
    let g = (((rate as f32) + 1.0f32) as f64).ln();
    let e = (((1.0 - value) as f32) as f64 * g).exp();
    (rate - (e - 1.0) as f32 as f64) / rate
}

/// FL's Fold (folds a signal back into 0..1).
pub fn fold(value: f64) -> f64 {
    let x = value * 2.0 - 1.0;
    let mut t = x.abs() * 0.25;
    t -= t.trunc();
    if t >= 0.25 {
        t = if t >= 0.75 {
            (t - 0.75) * 4.0 - 1.0
        } else {
            1.0 - (t - 0.25) * 4.0
        };
    } else {
        t *= 4.0;
    }
    if x < 0.0 {
        t = -t;
    }
    t / 2.0 + 0.5
}

/// FL's Warp(a, b).
pub fn warp(value: f64, amount: f64) -> f64 {
    let mut value = value;
    if value > 1.0 || value < 0.0 {
        value += amount;
    }
    value - (value / 1.0).trunc() * 1.0
}

/// What a formula can read besides its knobs.
#[derive(Debug)]
pub struct Inputs<'a> {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    /// Song position in quarter notes.
    pub song_time: f64,
    /// GetTempo.
    pub tempo: f64,
    /// Time: system time in ms.
    pub time_ms: f64,
    /// Date: days since 1899-12-30 (fraction = time of day).
    pub date: f64,
    /// 0..1 across the screen.
    pub mouse_x: f64,
    pub mouse_y: f64,
    /// Rand's generator state (None = a fixed sequence, as in the C++).
    pub rand_seed: Option<&'a mut u32>,
}

impl Default for Inputs<'_> {
    fn default() -> Self {
        Self {
            a: 0.0,
            b: 0.0,
            c: 0.0,
            song_time: 0.0,
            tempo: 120.0,
            time_ms: 0.0,
            date: 0.0,
            mouse_x: 0.0,
            mouse_y: 0.0,
            rand_seed: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Node {
    op: Op,
    value: f64,
    args: [i32; 3],
}

/// A compiled FL formula.
#[derive(Clone, Debug)]
pub struct Program {
    nodes: Vec<Node>,
    root: i32,
    timed: bool,
    dated: bool,
}

impl Program {
    /// Err(message) when the formula doesn't compile ("Unknown identifier 'x'", "Missing )"…).
    pub fn compile(text: &str) -> Result<Program, String> {
        let mut program = Program {
            nodes: Vec::new(),
            root: -1,
            timed: false,
            dated: false,
        };
        let mut compiler = Compiler {
            text: text.to_string(),
            pos: 0,
            error: String::new(),
        };
        program.root = compiler.level70(&mut program);
        compiler.skip();
        if program.root >= 0 && compiler.pos < compiler.text.len() {
            let rest: String = compiler.text[compiler.pos..].chars().take(8).collect();
            compiler.fail(&format!("Unexpected '{rest}'"));
        }
        if program.root < 0 || !compiler.error.is_empty() {
            return Err(if compiler.error.is_empty() {
                "Empty formula".to_string()
            } else {
                compiler.error
            });
        }
        Ok(program)
    }

    pub fn evaluate(&self, input: &mut Inputs) -> f64 {
        if self.root >= 0 {
            self.eval(self.root, input)
        } else {
            0.0
        }
    }

    /// Whether it reads the song position / the clock (its output moves on its own).
    pub fn uses_time(&self) -> bool {
        self.timed
    }

    pub fn uses_date(&self) -> bool {
        self.dated
    }

    fn eval(&self, index: i32, input: &mut Inputs) -> f64 {
        let n = self.nodes[index as usize];
        let arg = |this: &Program, k: usize, input: &mut Inputs| -> f64 {
            if n.args[k] >= 0 {
                this.eval(n.args[k], input)
            } else {
                0.0
            }
        };
        match n.op {
            Op::Num => n.value,
            Op::VarA => input.a,
            Op::VarB => input.b,
            Op::VarC => input.c,
            Op::SongTime => input.song_time,
            Op::GetTempo => input.tempo,
            Op::TimeMs => input.time_ms,
            Op::Date => input.date,
            Op::MouseX => input.mouse_x,
            Op::MouseY => input.mouse_y,
            Op::Rand => match input.rand_seed.as_deref_mut() {
                None => 0.5,
                // FL's Random (a Delphi LCG)
                Some(seed) => {
                    *seed = seed.wrapping_mul(134_775_813).wrapping_add(1);
                    *seed as f64 * (1.0 / 4_294_967_296.0)
                }
            },
            Op::Neg => -arg(self, 0, input),
            Op::Factorial => factorial_of(round_int(arg(self, 0, input)) as f64),
            Op::Percent => arg(self, 0, input) * 0.01,
            Op::Power => arg(self, 0, input).powf(arg(self, 1, input)),
            Op::Mul => arg(self, 0, input) * arg(self, 1, input),
            Op::Divide => arg(self, 0, input) / arg(self, 1, input),
            Op::IDiv => {
                let d = round_int(arg(self, 1, input));
                if d == 0 {
                    0.0
                } else {
                    (round_int(arg(self, 0, input)) / d) as f64
                }
            }
            Op::IMod => {
                let d = round_int(arg(self, 1, input));
                if d == 0 {
                    0.0
                } else {
                    (round_int(arg(self, 0, input)) % d) as f64
                }
            }
            Op::FMod => {
                let x = arg(self, 0, input);
                let d = arg(self, 1, input);
                if d == 0.0 {
                    0.0
                } else {
                    x - (x / d).trunc() * d
                }
            }
            Op::Add => arg(self, 0, input) + arg(self, 1, input),
            Op::Sub => arg(self, 0, input) - arg(self, 1, input),
            Op::Gt => {
                let (x, y) = (arg(self, 0, input), arg(self, 1, input));
                if x > y { 1.0 } else { 0.0 }
            }
            Op::Ge => {
                let (x, y) = (arg(self, 0, input), arg(self, 1, input));
                if y <= x + EPS { 1.0 } else { 0.0 }
            }
            Op::Le => {
                let (x, y) = (arg(self, 0, input), arg(self, 1, input));
                if x <= y + EPS { 1.0 } else { 0.0 }
            }
            Op::Lt => {
                let (x, y) = (arg(self, 0, input), arg(self, 1, input));
                if x < y { 1.0 } else { 0.0 }
            }
            Op::Ne => {
                let (x, y) = (arg(self, 0, input), arg(self, 1, input));
                if (x - y).abs() > EPS { 1.0 } else { 0.0 }
            }
            Op::Eq => {
                let (x, y) = (arg(self, 0, input), arg(self, 1, input));
                if (x - y).abs() < EPS { 1.0 } else { 0.0 }
            }
            Op::LNot => {
                if round_int(arg(self, 0, input)) == 0 { 1.0 } else { 0.0 }
            }
            Op::LOr => (round_int(arg(self, 0, input)) | round_int(arg(self, 1, input))) as f64,
            Op::LAnd => (round_int(arg(self, 0, input)) & round_int(arg(self, 1, input))) as f64,
            Op::LXor => (round_int(arg(self, 0, input)) ^ round_int(arg(self, 1, input))) as f64,
            Op::Shr => {
                ((round_int(arg(self, 0, input)) as u64) >> (round_int(arg(self, 1, input)) & 63)) as i64
                    as f64
            }
            Op::Shl => {
                ((round_int(arg(self, 0, input)) as u64) << (round_int(arg(self, 1, input)) & 63)) as i64
                    as f64
            }
            Op::FExp => arg(self, 0, input).exp(),
            Op::FIf => {
                if round_int(arg(self, 0, input)) != 0 {
                    arg(self, 1, input)
                } else {
                    arg(self, 2, input)
                }
            }
            Op::FSqr => {
                let x = arg(self, 0, input);
                x * x
            }
            Op::FSqrt => arg(self, 0, input).sqrt(),
            Op::FAbs => arg(self, 0, input).abs(),
            Op::FRound => round_int(arg(self, 0, input)) as f64,
            Op::FTrunc => arg(self, 0, input).trunc(),
            Op::FFloor => arg(self, 0, input).floor(),
            Op::FCeil => arg(self, 0, input).ceil(),
            Op::FLn => arg(self, 0, input).ln(),
            Op::FLog10 => arg(self, 0, input).log10(),
            Op::FLogN => arg(self, 1, input).ln() / arg(self, 0, input).ln(),
            Op::FIntPower => arg(self, 0, input).powf(round_int(arg(self, 1, input)) as f64),
            Op::FMax => {
                let (x, y) = (arg(self, 0, input), arg(self, 1, input));
                if y <= x { x } else { y }
            }
            Op::FMin => {
                let (x, y) = (arg(self, 0, input), arg(self, 1, input));
                if x <= y { x } else { y }
            }
            Op::FSin => arg(self, 0, input).sin(),
            Op::FCos => arg(self, 0, input).cos(),
            Op::FTan => arg(self, 0, input).tan(),
            Op::FArcSin => arg(self, 0, input).asin(),
            Op::FArcCos => arg(self, 0, input).acos(),
            Op::FArcTan2 => arg(self, 0, input).atan2(arg(self, 1, input)),
            Op::FSinh => arg(self, 0, input).sinh(),
            Op::FCosh => arg(self, 0, input).cosh(),
            Op::FTanh => arg(self, 0, input).tanh(),
            Op::FArcSinh => arg(self, 0, input).asinh(),
            Op::FArcCosh => arg(self, 0, input).acosh(),
            Op::FArcTanh => arg(self, 0, input).atanh(),
            Op::FDegToRad => arg(self, 0, input) * (PI / 180.0),
            Op::FRadToDeg => arg(self, 0, input) * (180.0 / PI),
            Op::FInter | Op::FInterNoSwap => {
                let x = round_int(arg(self, 0, input) * 1000.0);
                let lo = round_int(arg(self, 1, input) * 1000.0);
                let hi = round_int(arg(self, 2, input) * 1000.0);
                if n.op == Op::FInter && hi < lo {
                    if x < hi || lo < x { 0.0 } else { 1.0 }
                } else if x < lo || hi < x {
                    0.0
                } else {
                    1.0
                }
            }
            Op::FFold => fold(arg(self, 0, input)),
            Op::FWarp => warp(arg(self, 0, input), arg(self, 1, input)),
            Op::FMap => {
                let (x, lo, hi) = (arg(self, 0, input), arg(self, 1, input), arg(self, 2, input));
                x * (hi - lo) + lo
            }
            Op::FSeededRand => seeded_rand(arg(self, 0, input)) as f64,
            Op::FInt => arg(self, 0, input).trunc(),
            Op::FFrac => {
                let x = arg(self, 0, input);
                x - x.trunc()
            }
            Op::FIfE => {
                if arg(self, 0, input) == arg(self, 1, input) { 1.0 } else { 0.0 }
            }
            Op::FIfL => {
                if arg(self, 0, input) < arg(self, 1, input) { 1.0 } else { 0.0 }
            }
            Op::FIfG => {
                if arg(self, 0, input) > arg(self, 1, input) { 1.0 } else { 0.0 }
            }
            Op::FIfLE => {
                if arg(self, 0, input) <= arg(self, 1, input) { 1.0 } else { 0.0 }
            }
            Op::FIfGE => {
                if arg(self, 0, input) >= arg(self, 1, input) { 1.0 } else { 0.0 }
            }
            Op::FCase => {
                if arg(self, 0, input) == 1.0 {
                    arg(self, 1, input)
                } else {
                    arg(self, 2, input)
                }
            }
            Op::FSum => arg(self, 0, input) + arg(self, 1, input),
            Op::FLog2 => arg(self, 0, input).log2(),
            Op::FCot => 1.0 / arg(self, 0, input).tan(),
            Op::FArcTan => arg(self, 0, input).atan(),
            Op::FSec => {
                let c = arg(self, 0, input).cos();
                if c == 0.0 { 1.0 } else { 1.0 / c }
            }
            Op::FCoSec => {
                let s = arg(self, 0, input).sin();
                if s == 0.0 { 1.0 } else { 1.0 / s }
            }
            Op::FTension => tension(arg(self, 0, input), arg(self, 1, input)),
        }
    }
}

struct Compiler {
    text: String,
    pos: usize,
    error: String,
}

impl Compiler {
    fn node(&mut self, program: &mut Program, op: Op, a: i32, b: i32, c: i32, value: f64) -> i32 {
        program.nodes.push(Node {
            op,
            value,
            args: [a, b, c],
        });
        (program.nodes.len() - 1) as i32
    }

    fn skip(&mut self) {
        let bytes = self.text.as_bytes();
        while self.pos < bytes.len() && (bytes[self.pos] as char).is_whitespace() {
            self.pos += 1;
        }
    }

    fn fail(&mut self, message: &str) -> i32 {
        if self.error.is_empty() {
            self.error = message.to_string();
        }
        -1
    }

    // The next word (letters, digits, _), lowercase, without consuming it.
    fn peek_word(&mut self) -> String {
        self.skip();
        let bytes = self.text.as_bytes();
        let mut end = self.pos;
        while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
            end += 1;
        }
        if end == self.pos || bytes[self.pos].is_ascii_digit() {
            return String::new();
        }
        self.text[self.pos..end].to_lowercase()
    }

    fn take_word(&mut self, word: &str) -> bool {
        if self.peek_word() != word {
            return false;
        }
        self.pos += word.len();
        true
    }

    fn take_symbol(&mut self, symbol: &str) -> bool {
        self.skip();
        if !self.text[self.pos..].starts_with(symbol) {
            return false;
        }
        self.pos += symbol.len();
        true
    }

    // Precedence (tightest last in call chain): or/and/xor/shr/shl (70) < not (60) <
    // comparisons (50) < + - (40) < * / div mod fmod (30) < ^ (20) < unary/postfix (10).
    fn level70(&mut self, program: &mut Program) -> i32 {
        let mut left = self.level60(program);
        while left >= 0 {
            let op = if self.take_word("or") {
                Op::LOr
            } else if self.take_word("and") {
                Op::LAnd
            } else if self.take_word("xor") {
                Op::LXor
            } else if self.take_word("shr") {
                Op::Shr
            } else if self.take_word("shl") {
                Op::Shl
            } else {
                break;
            };
            let right = self.level60(program);
            if right < 0 {
                return -1;
            }
            left = self.node(program, op, left, right, -1, 0.0);
        }
        left
    }

    fn level60(&mut self, program: &mut Program) -> i32 {
        if self.take_word("not") {
            let operand = self.level60(program);
            return if operand < 0 {
                -1
            } else {
                self.node(program, Op::LNot, operand, -1, -1, 0.0)
            };
        }
        self.level50(program)
    }

    fn level50(&mut self, program: &mut Program) -> i32 {
        let mut left = self.level40(program);
        while left >= 0 {
            let op = if self.take_symbol(">=") {
                Op::Ge
            } else if self.take_symbol("<=") {
                Op::Le
            } else if self.take_symbol("<>") {
                Op::Ne
            } else if self.take_symbol(">") {
                Op::Gt
            } else if self.take_symbol("<") {
                Op::Lt
            } else if self.take_symbol("=") {
                Op::Eq
            } else if self.take_word("in") {
                Op::Eq
            } else {
                break;
            };
            let right = self.level40(program);
            if right < 0 {
                return -1;
            }
            left = self.node(program, op, left, right, -1, 0.0);
        }
        left
    }

    fn level40(&mut self, program: &mut Program) -> i32 {
        let mut left = self.level30(program);
        while left >= 0 {
            let op = if self.take_symbol("+") {
                Op::Add
            } else if self.take_symbol("-") {
                Op::Sub
            } else {
                break;
            };
            let right = self.level30(program);
            if right < 0 {
                return -1;
            }
            left = self.node(program, op, left, right, -1, 0.0);
        }
        left
    }

    fn level30(&mut self, program: &mut Program) -> i32 {
        let mut left = self.level20(program);
        while left >= 0 {
            let op = if self.take_symbol("*") {
                Op::Mul
            } else if self.take_symbol("/") {
                Op::Divide
            } else if self.take_word("div") {
                Op::IDiv
            } else if self.take_word("mod") {
                Op::IMod
            } else if self.take_word("fmod") {
                Op::FMod
            } else {
                break;
            };
            let right = self.level20(program);
            if right < 0 {
                return -1;
            }
            left = self.node(program, op, left, right, -1, 0.0);
        }
        left
    }

    fn level20(&mut self, program: &mut Program) -> i32 {
        let mut left = self.level10(program);
        while left >= 0 && self.take_symbol("^") {
            let right = self.level10(program);
            if right < 0 {
                return -1;
            }
            left = self.node(program, Op::Power, left, right, -1, 0.0);
        }
        left
    }

    fn level10(&mut self, program: &mut Program) -> i32 {
        if self.take_symbol("-") {
            let operand = self.level10(program);
            return if operand < 0 {
                -1
            } else {
                self.node(program, Op::Neg, operand, -1, -1, 0.0)
            };
        }
        if self.take_symbol("+") {
            return self.level10(program);
        }
        let mut value = self.primary(program);
        while value >= 0 {
            if self.take_symbol("!") {
                value = self.node(program, Op::Factorial, value, -1, -1, 0.0);
            } else if self.take_symbol("%") {
                value = self.node(program, Op::Percent, value, -1, -1, 0.0);
            } else {
                break;
            }
        }
        value
    }

    fn primary(&mut self, program: &mut Program) -> i32 {
        self.skip();
        if self.pos >= self.text.len() {
            return self.fail("Unexpected end of formula");
        }
        let ch = self.text.as_bytes()[self.pos] as char;
        if ch.is_ascii_digit() || ch == '.' {
            // shortcut: hex/inf/nan literals (strtod-only) not scanned; plain decimal + exponent only.
            let bytes = self.text.as_bytes();
            let start = self.pos;
            let mut end = start;
            let mut digits = false;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
                digits = true;
            }
            if end < bytes.len() && bytes[end] == b'.' {
                end += 1;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                    digits = true;
                }
            }
            if !digits {
                return self.fail("Bad number");
            }
            if end < bytes.len() && (bytes[end] == b'e' || bytes[end] == b'E') {
                let mut exp_end = end + 1;
                if exp_end < bytes.len() && (bytes[exp_end] == b'+' || bytes[exp_end] == b'-') {
                    exp_end += 1;
                }
                let exp_digits_start = exp_end;
                while exp_end < bytes.len() && bytes[exp_end].is_ascii_digit() {
                    exp_end += 1;
                }
                if exp_end > exp_digits_start {
                    end = exp_end;
                }
            }
            let v: f64 = match self.text[start..end].parse() {
                Ok(v) => v,
                Err(_) => return self.fail("Bad number"),
            };
            self.pos = end;
            return self.node(program, Op::Num, -1, -1, -1, v);
        }
        if self.take_symbol("(") {
            let inner = self.level70(program);
            if inner < 0 {
                return -1;
            }
            if !self.take_symbol(")") {
                return self.fail("Missing )");
            }
            return inner;
        }
        let word = self.peek_word();
        if word.is_empty() {
            return self.fail(&format!("Unexpected '{ch}'"));
        }
        self.pos += word.len();
        if word == "pi" {
            return self.node(program, Op::Num, -1, -1, -1, PI);
        }
        if let Some(op) = value_op(&word) {
            if self.take_symbol("(") && !self.take_symbol(")") {
                return self.fail("Missing )");
            }
            if matches!(
                op,
                Op::SongTime | Op::GetTempo | Op::TimeMs | Op::Date | Op::MouseX | Op::MouseY | Op::Rand
            ) {
                program.timed = true;
            }
            if op == Op::Date {
                program.dated = true;
            }
            return self.node(program, op, -1, -1, -1, 0.0);
        }
        let Some((op, arg_count)) = function_op(&word) else {
            return self.fail(&format!("Unknown identifier '{word}'"));
        };
        if !self.take_symbol("(") {
            return self.fail(&format!("Missing ( after {word}"));
        }
        let mut args = [-1i32; 3];
        for k in 0..arg_count {
            if k > 0 && !self.take_symbol(",") {
                return self.fail(&format!("{word} takes {arg_count} arguments"));
            }
            args[k] = self.level70(program);
            if args[k] < 0 {
                return -1;
            }
        }
        if !self.take_symbol(")") {
            return self.fail("Missing )");
        }
        if op == Op::FSeededRand {
            program.timed = true; // (only through its argument, but cheap to re-evaluate)
        }
        self.node(program, op, args[0], args[1], args[2], 0.0)
    }
}

/// The mixer effect's output law: clamp(formula, 0, 1); no program (or a
/// non-finite value) outputs 0, as in the C++ `FormulaEffect::process`.
pub fn effect_output(program: Option<&Program>, input: &mut Inputs) -> f32 {
    let Some(program) = program else {
        return 0.0;
    };
    let v = program.evaluate(input);
    if v.is_finite() {
        v.clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

// --- saved state (the plugin's 0xD5 record) -------------------------------------------

/// FL's saved state: i32 version, 3 x i32 knobs a, b, c (0...65536), the formula as a
/// short string (u8 length + ANSI), then the description (not read here, as in the C++).
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub version: i32,
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub formula: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: 2,
            a: 0.0,
            b: 0.0,
            c: 0.0,
            formula: "a+b+c".to_string(),
        }
    }
}

pub fn parse_state(data: &[u8]) -> Option<State> {
    if data.len() < 17 {
        return None;
    }
    let word = |i: usize| i32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    let version = word(0);
    if !(0..=64).contains(&version) {
        return None;
    }
    let knob = |raw: i32| (raw as f32 / 65536.0f32).clamp(0.0, 1.0);
    let length = data[16] as usize;
    if 17 + length > data.len() {
        return None;
    }
    Some(State {
        version,
        a: knob(word(1)),
        b: knob(word(2)),
        c: knob(word(3)),
        formula: String::from_utf8_lossy(&data[17..17 + length]).into_owned(),
    })
}

/// The state LYNX saves (version 2, no description) — what FL's own reader takes.
pub fn write_state(state: &State) -> Vec<u8> {
    let mut out = Vec::new();
    let raw = |k: f32| (k.clamp(0.0, 1.0) * 65536.0).round() as i32;
    out.extend_from_slice(&2i32.to_le_bytes());
    out.extend_from_slice(&raw(state.a).to_le_bytes());
    out.extend_from_slice(&raw(state.b).to_le_bytes());
    out.extend_from_slice(&raw(state.c).to_le_bytes());
    let text = &state.formula.as_bytes()[..state.formula.len().min(255)];
    out.push(text.len() as u8);
    out.extend_from_slice(text);
    out.extend_from_slice(&0i32.to_le_bytes()); // no description
    out
}

/// The formula of a slot's state ("a+b+c" when it has none, as FL's default preset).
pub fn formula_of(state: &[u8]) -> String {
    match parse_state(state) {
        Some(parsed) => parsed.formula,
        None => "a+b+c".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(formula: &str, a: f64, b: f64, c: f64, song_time: f64) -> f64 {
        let program = Program::compile(formula).expect("compiles");
        let mut input = Inputs {
            a,
            b,
            c,
            song_time,
            ..Inputs::default()
        };
        program.evaluate(&mut input)
    }

    fn near(x: f64, y: f64) -> bool {
        (x - y).abs() < 1e-9
    }

    // From tests/Feat133Tests.inc `formula_controller_language_follows_fl`.
    #[test]
    fn language_follows_fl() {
        assert!(near(eval("a+b+c", 0.1, 0.2, 0.3, 0.0), 0.6));
        assert!(near(eval("2+3*4", 0.0, 0.0, 0.0, 0.0), 14.0) && near(eval("(2+3)*4", 0.0, 0.0, 0.0, 0.0), 20.0));
        assert!(near(eval("2^3^2", 0.0, 0.0, 0.0, 0.0), 64.0)); // left to right
        assert!(near(eval("-2^2", 0.0, 0.0, 0.0, 0.0), 4.0)); // unary minus binds tighter than ^
        assert!(near(eval("1+2=3", 0.0, 0.0, 0.0, 0.0), 1.0) && near(eval("1+2<>3", 0.0, 0.0, 0.0, 0.0), 0.0));
        assert!(near(eval("not 0.4", 0.0, 0.0, 0.0, 0.0), 1.0));
        assert!(near(eval("not 0.5", 0.0, 0.0, 0.0, 0.0), 1.0));
        assert!(near(eval("not 0.6", 0.0, 0.0, 0.0, 0.0), 0.0)); // Round, ties to even
        assert!(near(eval("1 and 0 or 1", 0.0, 0.0, 0.0, 0.0), 1.0));
        assert!(near(eval("3 xor 1", 0.0, 0.0, 0.0, 0.0), 2.0) && near(eval("1 shl 3", 0.0, 0.0, 0.0, 0.0), 8.0));
        assert!(near(eval("7 div 2", 0.0, 0.0, 0.0, 0.0), 3.0) && near(eval("7 mod 4", 0.0, 0.0, 0.0, 0.0), 3.0));
        assert!(near(eval("5.5 fmod 2", 0.0, 0.0, 0.0, 0.0), 1.5));
        assert!(near(eval("50%", 0.0, 0.0, 0.0, 0.0), 0.5) && near(eval("3!", 0.0, 0.0, 0.0, 0.0), 6.0));
        assert!(near(eval("4!/2", 0.0, 0.0, 0.0, 0.0), 12.0));
        assert!(near(eval("Round(2.5)", 0.0, 0.0, 0.0, 0.0), 2.0) && near(eval("round(3.5)", 0.0, 0.0, 0.0, 0.0), 4.0));
        assert!(near(eval("Int(-1.5)", 0.0, 0.0, 0.0, 0.0), -1.0) && near(eval("Frac(1.25)", 0.0, 0.0, 0.0, 0.0), 0.25));
        assert!(near(eval("If(0.6,2,3)", 0.0, 0.0, 0.0, 0.0), 2.0) && near(eval("Case(1,2,3)", 0.0, 0.0, 0.0, 0.0), 2.0));
        assert!(near(eval("Case(0.9,2,3)", 0.0, 0.0, 0.0, 0.0), 3.0));
        assert!(near(
            eval("IfL(1,2)+IfG(1,2)*10+IfLE(2,2)*100+IfGE(1,2)*1000+IfE(2,2)*10000", 0.0, 0.0, 0.0, 0.0),
            10101.0
        ));
        assert!(near(eval("Inter(0.5,0.6,0.4)", 0.0, 0.0, 0.0, 0.0), 1.0));
        assert!(near(eval("Internoswap(0.5,0.6,0.4)", 0.0, 0.0, 0.0, 0.0), 0.0));
        assert!(near(eval("Inter(0.5,0.4,0.6)", 0.0, 0.0, 0.0, 0.0), 1.0));
        assert!(near(eval("Map(0.5,2,4)", 0.0, 0.0, 0.0, 0.0), 3.0));
        assert!(near(eval("Min(Max(a,b),c)", 0.9, 0.1, 0.5, 0.0), 0.5));
        assert!(near(eval("LogN(2,8)", 0.0, 0.0, 0.0, 0.0), 3.0));
        assert!(near(eval("Sqr(3)+Sqrt(16)", 0.0, 0.0, 0.0, 0.0), 13.0));
        assert!(near(eval("Neg(2)", 0.0, 0.0, 0.0, 0.0), -2.0) && near(eval("Sum(1,2)", 0.0, 0.0, 0.0, 0.0), 3.0));
        assert!(near(eval("Sec(0)", 0.0, 0.0, 0.0, 0.0), 1.0));
        assert!(near(eval("ArcTg(1)*4", 0.0, 0.0, 0.0, 0.0), PI));
        assert!(near(eval("pi", 0.0, 0.0, 0.0, 0.0), PI));
        assert!(near(eval("Fold(0.3)", 0.0, 0.0, 0.0, 0.0), 0.3));
        assert!(near(eval("Fold(1.2)", 0.0, 0.0, 0.0, 0.0), 0.8));
        assert!(near(eval("Fold(-0.25)", 0.0, 0.0, 0.0, 0.0), 0.25));
        assert!((eval("Warp(1.3,0)", 0.0, 0.0, 0.0, 0.0) - 0.3).abs() < 1e-12);
        assert!(near(eval("Tension(0.5,0)", 0.0, 0.0, 0.0, 0.0), 0.5));
        assert!(eval("Tension(0.5,10)", 0.0, 0.0, 0.0, 0.0) > 0.5);
        assert!(eval("Tension(0.5,-10)", 0.0, 0.0, 0.0, 0.0) < 0.5);
        assert!(near(eval("Tension(0,10)", 0.0, 0.0, 0.0, 0.0), 0.0));
        assert!((eval("Tension(1,10)", 0.0, 0.0, 0.0, 0.0) - 1.0).abs() < 1e-6);
        assert!(near(eval("Frac(SongTime)", 0.0, 0.0, 0.0, 2.25), 0.25));
        assert!(near(eval("SONGTIME()", 0.0, 0.0, 0.0, 3.0), 3.0)); // case-insensitive
        // FL's presets
        assert!(near(
            eval("a+Sin(SongTime*Pi*2*c)*(b-0.5)", 0.5, 1.0, 0.5, 0.5),
            0.5 + (PI * 0.5).sin() * 0.5
        ));
        assert!(near(
            eval("Round(a*(b*16+1))/(b*16+1)", 0.5, 18944.0 / 65536.0, 0.5, 0.0),
            (0.5f64 * (18944.0 / 65536.0 * 16.0 + 1.0)).round_ties_even() / (18944.0f64 / 65536.0 * 16.0 + 1.0)
        ));
        let s1 = eval("SeededRand(3)", 0.0, 0.0, 0.0, 0.0);
        let s2 = eval("SeededRand(3)", 0.0, 0.0, 0.0, 0.0);
        let s3 = eval("SeededRand(4)", 0.0, 0.0, 0.0, 0.0);
        assert!(s1 == s2 && s1 != s3 && (0.0..1.0).contains(&s1));
        // errors
        assert_eq!(Program::compile("a+(b").unwrap_err(), "Missing )");
        assert!(Program::compile("foo(1)").unwrap_err().contains("foo"));
        assert!(Program::compile("a+").is_err());
        assert!(Program::compile("").is_err());
    }

    // From tests/Feat133Tests.inc `formula_controller_state_import_and_output` (state half).
    #[test]
    fn state_roundtrip_and_output_law() {
        let st: Vec<u8> = vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5, b'a', b'+', b'b', b'+', b'c', 0, 0, 0, 0];
        let parsed = parse_state(&st).unwrap();
        assert_eq!(parsed.version, 2);
        assert_eq!(parsed.formula, "a+b+c");
        assert_eq!(parsed.a, 0.0);

        let mine = State {
            a: 0.5,
            b: 1.0,
            formula: "a*b+c".to_string(),
            ..State::default()
        };
        let bytes = write_state(&mine);
        let back = parse_state(&bytes).unwrap();
        assert_eq!(back.formula, "a*b+c");
        assert_eq!(back.a, 0.5f32);
        assert_eq!(back.b, 1.0f32);
        assert_eq!(back.c, 0.0f32);

        // Output law of the C++ effect test: a*b+c with (0.5, 1.0, 0.2) -> 0.7, clipped at 1.
        let program = Program::compile(&formula_of(&bytes)).unwrap();
        let mut input = Inputs {
            a: 0.5,
            b: 1.0,
            c: 0.2,
            ..Inputs::default()
        };
        assert!((effect_output(Some(&program), &mut input) - 0.7f32).abs() < 1e-6);
        input.a = 1.0;
        assert_eq!(effect_output(Some(&program), &mut input), 1.0f32);
        assert_eq!(effect_output(None, &mut input), 0.0f32);

        // Rejects: short, bad version, truncated formula.
        assert!(parse_state(&st[..16]).is_none());
        let mut bad = st.clone();
        bad[0] = 65;
        assert!(parse_state(&bad).is_none());
        assert!(parse_state(&st[..20]).is_none());
        assert_eq!(formula_of(&[]), "a+b+c");
    }

    #[test]
    fn timed_flags_and_rand_sequence() {
        assert!(Program::compile("Frac(SongTime)").unwrap().uses_time());
        assert!(Program::compile("Date").unwrap().uses_date());
        assert!(!Program::compile("a+b").unwrap().uses_time());
        let program = Program::compile("Rand+Rand").unwrap();
        let mut seed = 0x2545_F491u32;
        let mut input = Inputs {
            rand_seed: Some(&mut seed),
            ..Inputs::default()
        };
        let first = program.evaluate(&mut input);
        let second = program.evaluate(&mut input);
        assert!(first != second && (0.0..2.0).contains(&first));
        // No seed: the fixed 0.5 sequence.
        let mut no_seed = Inputs::default();
        assert_eq!(program.evaluate(&mut no_seed), 1.0);
    }

    // From tests/Feat133Tests.inc formula_controller_language_follows_fl: further functions and
    // the case-insensitive variable names.
    #[test]
    fn functions_and_case_branches() {
        let e = |f: &str| eval(f, 0.0, 0.0, 0.0, 0.0);
        assert!(near(e("LOG2(8)"), 3.0));
        assert!(near(e("Pow(2,5)"), 32.0));
        assert!(near(e("IntPower(2,10)"), 1024.0));
        assert!(near(e("Atan2(1,1)*4"), PI));
        assert!(near(e("DegToRad(180)"), PI));
        assert!(near(e("RadToDeg(pi)"), 180.0));
        assert!(near(e("ArcSinh(0)+ArcCosh(1)+ArcTanh(0)"), 0.0));
        assert!(near(e("CTg(pi/4)"), 1.0));
        assert!((e("Sec(pi/4)") - 2.0f64.sqrt()).abs() < 1e-9);
        assert!((e("CoSec(pi/2)") - 1.0).abs() < 1e-9);
        assert!(near(eval("A+B", 0.1, 0.2, 0.0, 0.0), 0.3));

        for bad in ["sin()", "sin(1,2)", "2+*3", "((1)"] {
            assert!(Program::compile(bad).is_err(), "{bad}");
        }
    }

    // From FormulaController.cpp's Inter / If / Case branches: Inter swaps an inverted
    // range, InterNoSwap does not, and any non-zero condition is true.
    #[test]
    fn conditional_and_inter_edges() {
        let e = |f: &str| eval(f, 0.0, 0.0, 0.0, 0.0);
        assert_eq!(e("Inter(0.5,0.6,0.4)"), 1.0); // the range is reversed: inside
        assert_eq!(e("Inter(0.3,0.6,0.4)"), 0.0); // below both
        assert_eq!(e("Inter(0.7,0.6,0.4)"), 0.0); // above both
        assert_eq!(e("InterNoSwap(0.5,0.6,0.4)"), 0.0); // no reversal
        assert_eq!(e("Inter(0.7,0.4,0.6)"), 0.0); // normal range, outside
        assert_eq!(e("If(-1,2,3)"), 2.0); // non-zero is true
        assert_eq!(e("Case(0,2,3)"), 3.0);
    }

    // From FormulaController.cpp's arithmetic branches: a zero divisor gives 0, integer
    // division truncates, shift counts are masked to 6 bits, shr is unsigned.
    #[test]
    fn arithmetic_edge_branches() {
        let e = |f: &str| eval(f, 0.0, 0.0, 0.0, 0.0);
        assert_eq!((e("1 div 0"), e("1 mod 0"), e("1 fmod 0")), (0.0, 0.0, 0.0));
        assert_eq!((e("-7 div 2"), e("-7 mod 4")), (-3.0, -3.0));
        assert_eq!(e("5 shl 65"), e("5 shl 1"));
        assert_eq!(e("-1 shr 1"), i64::MAX as f64);
        assert_eq!((e("2>1"), e("1>=1"), e("1<=1"), e("1<2")), (1.0, 1.0, 1.0, 1.0));
        assert_eq!((e("1=1"), e("1<>2")), (1.0, 1.0));
        assert_eq!((e("1=2"), e("1<>1")), (0.0, 0.0));
    }

    // From FormulaController.cpp's precedence: and/or/xor/shl/shr share one level and run
    // left to right, `not` binds tighter than them, unary minus tighter than `^`.
    #[test]
    fn operator_precedence_branches() {
        let e = |f: &str| eval(f, 0.0, 0.0, 0.0, 0.0);
        assert!(near(e("1 or 0 and 0"), 0.0)); // (1 or 0) and 0
        assert!(near(e("not 1 or 1"), 1.0)); // (not 1) or 1
        assert!(near(e("1 or 1 shl 2"), 4.0)); // (1 or 1) shl 2
        assert!(near(e("1 xor 3 xor 2"), 0.0)); // left to right
        assert!(near(e("-2*-3"), 6.0));
        assert!(near(e("2^-1"), 0.5));
    }

    // From FormulaController.cpp's variable branches: tempo, system time, date and mouse position.
    #[test]
    fn environment_variables() {
        let program = Program::compile("GetTempo+Time/1000+Date+MouseX+MouseY").unwrap();
        let mut input = Inputs {
            tempo: 120.0,
            time_ms: 2000.0,
            date: 45000.0,
            mouse_x: 0.25,
            mouse_y: 0.75,
            ..Inputs::default()
        };
        assert_eq!(program.evaluate(&mut input), 120.0 + 2.0 + 45000.0 + 1.0);
        assert!(near(eval("Gettempo", 0.0, 0.0, 0.0, 0.0), 120.0)); // case-insensitive, the default tempo
    }

    // Derived from FormulaController.cpp parseState / writeState: knobs clamp to 0…1, the text to 255
    // bytes, and versions outside 0…64 are rejected.
    #[test]
    fn state_edges_clamp_and_reject() {
        let s = State { a: -1.0, b: 2.0, c: 0.5, formula: "x".repeat(300), ..State::default() };
        let bytes = write_state(&s);
        assert_eq!(bytes[16], 255);
        let back = parse_state(&bytes).unwrap();
        assert_eq!((back.a, back.b, back.c), (0.0, 1.0, 0.5));
        assert_eq!(back.formula.len(), 255);

        let mut v = bytes.clone();
        for version in [0i32, 64] {
            v[0..4].copy_from_slice(&version.to_le_bytes());
            assert!(parse_state(&v).is_some());
        }
        for version in [-1i32, 65] {
            v[0..4].copy_from_slice(&version.to_le_bytes());
            assert!(parse_state(&v).is_none());
        }

        let mut cut = bytes.clone();
        cut[16] = 200;
        cut.truncate(17 + 199); // one byte short of the text
        assert!(parse_state(&cut).is_none());
        assert!(parse_state(&[0u8; 16]).is_none());
        assert_eq!(formula_of(&cut), "a+b+c");
        assert_eq!(parse_state(&write_state(&State { formula: String::new(), ..State::default() })).unwrap().formula, "");
    }
}
