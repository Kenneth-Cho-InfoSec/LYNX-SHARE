//! FL's "Mapping formula" of a controller link (form TMIDIInputForm "Remote control settings", FormulaEdit "Input to
//! output mapping formula"; round 190bt): an expression over the variable `Input` (the controller's position, 0…1)
//! whose result, limited to 0…1, is the linked control's position. An empty formula or just "Input" (any letter
//! case) is FL's "(default 1:1 mapping)".
//!
//! Clean-room: the function names, their argument counts and what each returns were read from FL's behaviour
//! (static study); the parser and evaluator are LYNX's own. Port of `core/LinkFormula.{h,cpp}`.

use std::cell::RefCell;

const PI: f64 = std::f64::consts::PI;

fn lower(s: &str) -> String {
    s.bytes().map(|c| c.to_ascii_lowercase() as char).collect()
}

fn trimmed(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace())
}

// Round half to even, as FL's Round() does.
fn round_even(x: f64) -> f64 {
    x.round_ties_even()
}

fn truth(b: bool) -> f64 {
    if b { 1.0 } else { 0.0 }
}

thread_local! {
    static RANDOM_STATE: RefCell<u32> = const { RefCell::new(0x9e37_79b9) };
}

fn next_random() -> f64 {
    RANDOM_STATE.with(|cell| {
        let mut s = cell.borrow_mut();
        *s ^= *s << 13;
        *s ^= *s >> 17;
        *s ^= *s << 5;
        (*s >> 8) as f64 / (1u32 << 24) as f64
    })
}

fn seeded_random(seed: f64) -> f64 {
    let mut bits = seed.to_bits();
    bits ^= bits >> 33;
    bits = bits.wrapping_mul(0xff51_afd7_ed55_8ccd);
    bits ^= bits >> 33;
    bits = bits.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    bits ^= bits >> 33;
    (bits >> 40) as f64 / (1u64 << 24) as f64
}

type FnPtr = fn(&[f64; 3]) -> f64;

struct Function {
    name: &'static str,
    arity: i32,
    call: FnPtr,
}

// FL's FMod: x - Trunc (x / y) * y (keeps the sign of x) [H 0x477690].
fn fl_mod(x: f64, y: f64) -> f64 {
    let q = x / y;
    if !q.is_finite() {
        return f64::NAN;
    }
    x - q.trunc() * y
}

// x! (the factorial of x rounded) [H 0xbae800].
fn factorial(x: f64) -> f64 {
    let n = round_even(x);
    if n < 0.0 {
        return f64::NAN;
    }
    if n > 170.0 {
        return f64::INFINITY;
    }
    let mut r = 1.0f64;
    let mut i = 2i32;
    while i <= n as i32 {
        r *= i as f64;
        i += 1;
    }
    r
}

// The names FL's formula accepts. First FL's own additions, then the general maths set of its expression parser.
const FUNCTIONS: &[Function] = &[
    Function { name: "rand", arity: 0, call: |_| next_random() },
    Function { name: "seededrand", arity: 1, call: |a| seeded_random(a[0]) },
    Function { name: "min", arity: 2, call: |a| if a[1] <= a[0] { a[1] } else { a[0] } },
    Function { name: "max", arity: 2, call: |a| if a[0] <= a[1] { a[1] } else { a[0] } },
    Function { name: "int", arity: 1, call: |a| a[0].trunc() },
    Function { name: "round", arity: 1, call: |a| round_even(a[0]) },
    Function { name: "frac", arity: 1, call: |a| a[0] - a[0].trunc() },
    Function { name: "ife", arity: 2, call: |a| truth(a[0] == a[1]) },
    Function { name: "ifl", arity: 2, call: |a| truth(a[0] < a[1]) },
    Function { name: "ifg", arity: 2, call: |a| truth(a[0] > a[1]) },
    Function { name: "ifle", arity: 2, call: |a| truth(a[0] <= a[1]) },
    Function { name: "ifge", arity: 2, call: |a| truth(a[0] >= a[1]) },
    Function { name: "case", arity: 3, call: |a| if a[0] == 1.0 { a[1] } else { a[2] } },
    Function { name: "sum", arity: 2, call: |a| a[0] + a[1] },
    Function { name: "neg", arity: 1, call: |a| -a[0] },
    Function { name: "log2", arity: 1, call: |a| a[0].log2() },
    Function { name: "tg", arity: 1, call: |a| a[0].tan() },
    Function { name: "ctg", arity: 1, call: |a| 1.0 / a[0].tan() },
    Function { name: "arctg", arity: 1, call: |a| a[0].atan() },
    Function { name: "sec", arity: 1, call: |a| { let c = a[0].cos(); if c == 0.0 { 1.0 } else { 1.0 / c } } },
    Function { name: "cosec", arity: 1, call: |a| { let s = a[0].sin(); if s == 0.0 { 1.0 } else { 1.0 / s } } },
    Function { name: "tension", arity: 2, call: |a| tension(a[0], a[1]) },
    Function { name: "exp", arity: 1, call: |a| a[0].exp() },
    Function { name: "if", arity: 3, call: |a| if a[0] != 0.0 { a[1] } else { a[2] } },
    Function { name: "sqr", arity: 1, call: |a| a[0] * a[0] },
    Function { name: "sqrt", arity: 1, call: |a| a[0].sqrt() },
    Function { name: "abs", arity: 1, call: |a| a[0].abs() },
    Function { name: "trunc", arity: 1, call: |a| a[0].trunc() },
    Function { name: "floor", arity: 1, call: |a| a[0].floor() },
    Function { name: "ceil", arity: 1, call: |a| a[0].ceil() },
    Function { name: "ln", arity: 1, call: |a| a[0].ln() },
    Function { name: "log10", arity: 1, call: |a| a[0].log10() },
    Function { name: "logn", arity: 2, call: |a| a[1].ln() / a[0].ln() },
    Function { name: "power", arity: 2, call: |a| a[0].powf(a[1]) },
    Function { name: "pow", arity: 2, call: |a| a[0].powf(a[1]) },
    Function { name: "intpower", arity: 2, call: |a| a[0].powf(a[1].trunc()) },
    Function { name: "sin", arity: 1, call: |a| a[0].sin() },
    Function { name: "cos", arity: 1, call: |a| a[0].cos() },
    Function { name: "tan", arity: 1, call: |a| a[0].tan() },
    Function { name: "arcsin", arity: 1, call: |a| a[0].asin() },
    Function { name: "arccos", arity: 1, call: |a| a[0].acos() },
    Function { name: "arctan", arity: 1, call: |a| a[0].atan() },
    Function { name: "arctan2", arity: 2, call: |a| a[0].atan2(a[1]) },
    Function { name: "atan2", arity: 2, call: |a| a[0].atan2(a[1]) },
    Function { name: "sinh", arity: 1, call: |a| a[0].sinh() },
    Function { name: "cosh", arity: 1, call: |a| a[0].cosh() },
    Function { name: "tanh", arity: 1, call: |a| a[0].tanh() },
    Function { name: "arcsinh", arity: 1, call: |a| a[0].asinh() },
    Function { name: "arccosh", arity: 1, call: |a| a[0].acosh() },
    Function { name: "arctanh", arity: 1, call: |a| a[0].atanh() },
    Function { name: "degtorad", arity: 1, call: |a| a[0] * PI / 180.0 },
    Function { name: "radtodeg", arity: 1, call: |a| a[0] * 180.0 / PI },
    // FL's own expression functions (round 190cs, [H 0xbaec40] registrations, laws read from each handler):
    // inter (x, a, b): 1 when x lies between a and b (either order), else 0; internoswap: the same with a <= b
    // only. Both compare at 1/1000 steps (each value is rounded to thousandths first) [H 0xbae920, 0xbae9c0].
    Function { name: "inter", arity: 3, call: |a| inter_value(a[0], a[1], a[2], true) },
    Function { name: "internoswap", arity: 3, call: |a| inter_value(a[0], a[1], a[2], false) },
    // fold (x): a triangle that goes 0 -> 1 -> 0 as x runs 0 -> 1 -> 2 (period 2, any x) [H 0xbaea40].
    Function { name: "fold", arity: 1, call: |a| fold_value(a[0]) },
    // warp (x, p): x inside 0...1 stays (1 itself wraps to 0); outside, x + p wrapped by FMod 1 [H 0xbaebb0].
    Function { name: "warp", arity: 2, call: |a| warp_value(a[0], a[1]) },
    Function { name: "map", arity: 3, call: |a| a[0] * (a[2] - a[1]) + a[1] },
];

fn inter_value(x: f64, a: f64, b: f64, swap: bool) -> f64 {
    let r = |v: f64| (v * 1000.0).round_ties_even();
    let (xi, ai, bi) = (r(x), r(a), r(b));
    if swap && !(ai < bi) {
        return truth(!(xi < bi || ai < xi));
    }
    truth(!(xi < ai || bi < xi))
}

fn fold_value(x: f64) -> f64 {
    let v = x * 2.0 - 1.0;
    let mut t = v.abs() * 0.25;
    t -= t.floor();
    let mut r;
    if t < 0.25 {
        r = t * 4.0;
    } else if t < 0.75 {
        r = 1.0 - (t - 0.25) * 4.0;
    } else {
        r = (t - 0.75) * 4.0 - 1.0;
    }
    if v < 0.0 {
        r = -r;
    }
    r / 2.0 + 0.5
}

fn warp_value(x: f64, p: f64) -> f64 {
    let x = if x > 1.0 || x < 0.0 { x + p } else { x };
    fl_mod(x, 1.0)
}

// FL compares with a tiny tolerance: |a - b| < 1e-30 [H 0xbae410].
fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < 1.0e-30
}

fn find_function(name: &str) -> Option<&'static Function> {
    FUNCTIONS.iter().find(|f| f.name == name)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Number,
    Input,
    Call,
    Add,
    Sub,
    Mul,
    Div,
    IntDiv,
    Mod,
    Fmod,
    Power,
    Neg,
    LogicalNot,
    Factorial,
    Percent,
    LogicalAnd,
    LogicalOr,
    LogicalXor,
    Shl,
    Shr,
    Equal,
    NotEqual,
    Less,
    Greater,
    LessEqual,
    GreaterEqual,
}

#[derive(Clone)]
struct Node {
    op: Op,
    value: f64,
    function: Option<usize>, // index into FUNCTIONS
    args: [i32; 3],
}

impl Default for Node {
    fn default() -> Self {
        Self { op: Op::Number, value: 0.0, function: None, args: [-1, -1, -1] }
    }
}

#[derive(Clone, Default)]
struct Program {
    nodes: Vec<Node>,
    root: i32,
}

impl Program {
    fn run(&self, n: i32, input: f64) -> f64 {
        let node = &self.nodes[n as usize];
        let whole = |v: f64| -> i64 {
            // (std::int64_t) std::trunc (std::clamp (v, -9.0e18, 9.0e18)); NaN clamps to NaN, whose cast
            // is the x86 indefinite value in C++ — mirrored here.
            if v.is_nan() {
                return i64::MIN;
            }
            v.clamp(-9.0e18, 9.0e18).trunc() as i64
        };
        let a = |this: &Program| this.run(node.args[0], input);
        let b = |this: &Program| this.run(node.args[1], input);
        match node.op {
            Op::Number => node.value,
            Op::Input => input,
            Op::Call => {
                let f = &FUNCTIONS[node.function.unwrap()];
                let mut values = [0.0f64; 3];
                for i in 0..f.arity as usize {
                    values[i] = self.run(node.args[i], input);
                }
                (f.call)(&values)
            }
            Op::Add => a(self) + b(self),
            Op::Sub => a(self) - b(self),
            Op::Mul => a(self) * b(self),
            Op::Div => a(self) / b(self),
            Op::IntDiv => {
                let d = whole(b(self));
                if d == 0 { f64::NAN } else { (whole(a(self)) / d) as f64 }
            }
            Op::Mod => {
                let d = whole(b(self));
                if d == 0 { f64::NAN } else { (whole(a(self)) % d) as f64 }
            }
            Op::Fmod => fl_mod(a(self), b(self)),
            Op::Power => a(self).powf(b(self)),
            Op::Neg => -a(self),
            Op::LogicalNot => truth(round_even(a(self)) == 0.0),
            Op::Factorial => factorial(a(self)),
            Op::Percent => a(self) * 0.01,
            Op::LogicalAnd => truth(a(self) != 0.0 && b(self) != 0.0),
            Op::LogicalOr => truth(a(self) != 0.0 || b(self) != 0.0),
            Op::LogicalXor => truth((a(self) != 0.0) != (b(self) != 0.0)),
            Op::Shl => (whole(a(self)).wrapping_shl(whole(b(self)).clamp(0, 62) as u32)) as f64,
            Op::Shr => (whole(a(self)) >> whole(b(self)).clamp(0, 62)) as f64,
            Op::Equal => truth(same(a(self), b(self))),
            Op::NotEqual => truth(!same(a(self), b(self))),
            Op::Less => truth(a(self) < b(self)),
            Op::Greater => truth(a(self) > b(self)),
            Op::LessEqual => truth(a(self) <= b(self)),
            Op::GreaterEqual => truth(a(self) >= b(self)),
        }
    }
}

// FL's expression parser, as its operator table registers it ([H 0xbaec40]; a lower number binds tighter):
//   10  prefix - and +, postfix ! (factorial) and % (hundredths), "in" (equality)
//   20  ^
//   30  * / div mod fmod
//   40  + -
//   50  > >= <= < <> =
//   60  not
//   70  or and xor shl shr
// So the unary minus binds tighter than ^: -Input^2 = (-Input)^2, as FL draws it. Equal levels group from the left.
// Its checks run in FL's order: names first ("Invalid identifier: "), then brackets ("Unequal brackets"), then the
// neighbours of brackets and operands, then the tree ("Syntax error: function or operand has too few arguments",
// "Too many arguments", "Syntax error") [H 0xbab340, 0xbacb80, 0xba9ee0, strings near 0xbadab0].
#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenKind {
    Number,
    Name,
    Symbol,
}

#[derive(Clone)]
struct Token {
    kind: TokenKind,
    text: String,  // as typed (names), the symbol
    lower: String, // names in lower case
    value: f64,
    at: usize,
}

fn is_operator_word(w: &str) -> bool {
    matches!(w, "div" | "mod" | "fmod" | "and" | "or" | "xor" | "not" | "shl" | "shr" | "in")
}

fn is_operand_name(w: &str) -> bool {
    w == "input" || w == "pi"
}

struct Parser<'a> {
    text: &'a str,
    nodes: Vec<Node>,
    tokens: Vec<Token>,
    pos: usize,
    depth: i32,
    failed: bool,
    message: String,
    error_at: usize,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            nodes: Vec::new(),
            tokens: Vec::new(),
            pos: 0,
            depth: 0,
            failed: false,
            message: String::new(),
            error_at: 0,
        }
    }

    fn parse(&mut self) -> i32 {
        if !self.tokenize() || !self.check_names() || !self.check_brackets() || !self.check_neighbours() {
            return -1;
        }
        let root = self.level70();
        if !self.failed && self.pos < self.tokens.len() {
            let at = self.tokens[self.pos].at;
            self.fail("Syntax error", at);
        }
        if self.failed { -1 } else { root }
    }

    fn fail(&mut self, what: &str, where_at: usize) {
        if self.failed {
            return;
        }
        self.failed = true;
        self.message = what.to_string();
        self.error_at = where_at.min(self.text.len());
    }

    fn tokenize(&mut self) -> bool {
        let bytes = self.text.as_bytes();
        let mut at = 0usize;
        while at < bytes.len() {
            let c = bytes[at];
            if c.is_ascii_whitespace() {
                at += 1;
                continue;
            }
            let tok_at = at;
            let mut t = Token { kind: TokenKind::Symbol, text: String::new(), lower: String::new(), value: 0.0, at: tok_at };
            if c.is_ascii_digit() || c == b'.' || c == b'$' {
                t.kind = TokenKind::Number;
                if !self.number(&mut at, &mut t.value) {
                    return false;
                }
            } else if c.is_ascii_alphabetic() || c == b'_' {
                t.kind = TokenKind::Name;
                while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                    at += 1;
                }
                t.text = self.text[tok_at..at].to_string();
                t.lower = lower(&t.text);
            } else {
                t.kind = TokenKind::Symbol;
                for two in ["<>", "<=", ">="] {
                    if self.text[at..].starts_with(two) {
                        t.text = two.to_string();
                    }
                }
                if t.text.is_empty() {
                    if !b"+-*/^()!%,<>=".contains(&c) {
                        self.fail("Syntax error", at);
                        return false;
                    }
                    t.text = (c as char).to_string();
                }
                at += t.text.len();
            }
            self.tokens.push(t);
        }
        if self.tokens.is_empty() {
            self.fail("Syntax error: function or operand has too few arguments", 0);
            return false;
        }
        true
    }

    fn number(&mut self, at: &mut usize, value: &mut f64) -> bool {
        let bytes = self.text.as_bytes();
        let start = *at;
        if bytes[*at] == b'$' {
            // hexadecimal
            *at += 1;
            let digits = *at;
            while *at < bytes.len() && bytes[*at].is_ascii_hexdigit() {
                *at += 1;
            }
            if *at == digits {
                self.fail("Syntax error", start);
                return false;
            }
            let mut v: u64 = 0;
            for &d in &bytes[digits..*at] {
                let d = (d as char).to_digit(16).unwrap() as u64;
                v = v.saturating_mul(16).saturating_add(d);
            }
            *value = v as f64;
            return true;
        }
        while *at < bytes.len() && bytes[*at].is_ascii_digit() {
            *at += 1;
        }
        if *at < bytes.len() && bytes[*at] == b'.' {
            *at += 1;
            while *at < bytes.len() && bytes[*at].is_ascii_digit() {
                *at += 1;
            }
        }
        if *at < bytes.len() && (bytes[*at] == b'e' || bytes[*at] == b'E') {
            let mut p = *at + 1;
            if p < bytes.len() && (bytes[p] == b'+' || bytes[p] == b'-') {
                p += 1;
            }
            if p < bytes.len() && bytes[p].is_ascii_digit() {
                while p < bytes.len() && bytes[p].is_ascii_digit() {
                    p += 1;
                }
                *at = p;
            }
        }
        let token = &self.text[start..*at];
        if token == "." {
            self.fail("Syntax error", start);
            return false;
        }
        *value = token.parse::<f64>().unwrap_or(0.0); // (the C locale: '.' is the decimal point)
        true
    }

    fn check_names(&mut self) -> bool {
        for i in 0..self.tokens.len() {
            let t = &self.tokens[i];
            if t.kind == TokenKind::Name
                && !is_operand_name(&t.lower)
                && !is_operator_word(&t.lower)
                && find_function(&t.lower).is_none()
            {
                let (text, at) = (t.text.clone(), t.at);
                self.fail(&format!("Invalid identifier: {text}"), at);
                return false;
            }
        }
        true
    }

    fn check_brackets(&mut self) -> bool {
        let mut depth_now = 0i32;
        for t in &self.tokens {
            if self.is_symbol_t(t, "(") {
                depth_now += 1;
            } else if self.is_symbol_t(t, ")") {
                depth_now -= 1;
            }
        }
        if depth_now != 0 {
            self.fail("Unequal brackets", 0);
            return false;
        }
        true
    }

    fn is_symbol_t(&self, t: &Token, s: &str) -> bool {
        t.kind == TokenKind::Symbol && t.text == s
    }

    fn is_operand(t: &Token) -> bool {
        t.kind == TokenKind::Number || (t.kind == TokenKind::Name && is_operand_name(&t.lower))
    }

    fn check_neighbours(&mut self) -> bool {
        for i in 0..self.tokens.len().saturating_sub(1) {
            let (a_kind, a_text, a_lower, a_at) = {
                let a = &self.tokens[i];
                (a.kind, a.text.clone(), a.lower.clone(), a.at)
            };
            let (b_kind, b_text, b_at) = {
                let b = &self.tokens[i + 1];
                (b.kind, b.text.clone(), b.at)
            };
            let a_is = |s: &str| a_kind == TokenKind::Symbol && a_text == s;
            let b_is = |s: &str| b_kind == TokenKind::Symbol && b_text == s;
            let b_operand = b_kind == TokenKind::Number
                || (b_kind == TokenKind::Name && is_operand_name(&self.tokens[i + 1].lower));
            let a_operand = a_kind == TokenKind::Number || (a_kind == TokenKind::Name && is_operand_name(&a_lower));
            let call_before = i > 0
                && self.tokens[i - 1].kind == TokenKind::Name
                && find_function(&self.tokens[i - 1].lower).is_some();
            let mut what = String::new();
            if a_is("(") && b_is(")") && !call_before {
                what = "Empty brackets ()".to_string();
            } else if a_is(")") && b_is("(") {
                what = "Missing operand between )(".to_string();
            } else if a_is(")") && b_operand {
                what = "Missing operand between ) and constant/variable".to_string();
            } else if a_operand && b_is("(") {
                what = "Missing operand between constant/variable and (".to_string();
            } else if a_operand && b_operand {
                let first = if a_kind == TokenKind::Name {
                    a_lower.clone()
                } else {
                    self.text[a_at..b_at].to_string()
                };
                what = format!("{first} two space limited variables/constants");
            }
            if !what.is_empty() {
                while what.starts_with(' ') {
                    what.remove(0);
                }
                let cleaned = single_spaced(&what);
                self.fail(&cleaned, b_at);
                return false;
            }
        }
        true
    }

    fn peek_symbol(&self, s: &str) -> bool {
        self.pos < self.tokens.len() && self.is_symbol_t(&self.tokens[self.pos], s)
    }

    fn peek_word(&self, w: &str) -> bool {
        self.pos < self.tokens.len()
            && self.tokens[self.pos].kind == TokenKind::Name
            && self.tokens[self.pos].lower == w
    }

    fn take_symbol(&mut self, s: &str) -> bool {
        if !self.peek_symbol(s) {
            return false;
        }
        self.pos += 1;
        true
    }

    fn take_word(&mut self, w: &str) -> bool {
        if !self.peek_word(w) {
            return false;
        }
        self.pos += 1;
        true
    }

    fn here_at(&self) -> usize {
        if self.pos < self.tokens.len() {
            self.tokens[self.pos].at
        } else {
            self.text.len()
        }
    }

    fn add(&mut self, op: Op, a: i32, b: i32) -> i32 {
        let mut n = Node::default();
        n.op = op;
        n.args[0] = a;
        n.args[1] = b;
        self.nodes.push(n);
        self.nodes.len() as i32 - 1
    }

    fn enter(&mut self) -> bool {
        self.depth += 1;
        if self.depth > 200 {
            let at = self.here_at();
            self.fail("Syntax error", at);
            return false;
        }
        true
    }

    fn level70(&mut self) -> i32 {
        if !self.enter() {
            return -1;
        }
        let mut left = self.level60();
        while !self.failed {
            let op = if self.take_word("or") {
                Op::LogicalOr
            } else if self.take_word("and") {
                Op::LogicalAnd
            } else if self.take_word("xor") {
                Op::LogicalXor
            } else if self.take_word("shl") {
                Op::Shl
            } else if self.take_word("shr") {
                Op::Shr
            } else {
                break;
            };
            let right = self.level60();
            left = self.add(op, left, right);
        }
        self.depth -= 1;
        left
    }

    fn level60(&mut self) -> i32 {
        if self.take_word("not") {
            if !self.enter() {
                return -1;
            }
            let operand = self.level60();
            let r = self.add(Op::LogicalNot, operand, -1);
            self.depth -= 1;
            return r;
        }
        self.level50()
    }

    fn level50(&mut self) -> i32 {
        let mut left = self.level40();
        while !self.failed {
            let op = if self.take_symbol("<>") {
                Op::NotEqual
            } else if self.take_symbol("<=") {
                Op::LessEqual
            } else if self.take_symbol(">=") {
                Op::GreaterEqual
            } else if self.take_symbol("<") {
                Op::Less
            } else if self.take_symbol(">") {
                Op::Greater
            } else if self.take_symbol("=") {
                Op::Equal
            } else {
                break;
            };
            let right = self.level40();
            left = self.add(op, left, right);
        }
        left
    }

    fn level40(&mut self) -> i32 {
        let mut left = self.level30();
        while !self.failed {
            let op = if self.take_symbol("+") {
                Op::Add
            } else if self.take_symbol("-") {
                Op::Sub
            } else {
                break;
            };
            let right = self.level30();
            left = self.add(op, left, right);
        }
        left
    }

    fn level30(&mut self) -> i32 {
        let mut left = self.level20();
        while !self.failed {
            let op = if self.take_symbol("*") {
                Op::Mul
            } else if self.take_symbol("/") {
                Op::Div
            } else if self.take_word("div") {
                Op::IntDiv
            } else if self.take_word("mod") {
                Op::Mod
            } else if self.take_word("fmod") {
                Op::Fmod
            } else {
                break;
            };
            let right = self.level20();
            left = self.add(op, left, right);
        }
        left
    }

    fn level20(&mut self) -> i32 {
        let mut left = self.level10();
        while !self.failed && self.take_symbol("^") {
            let right = self.level10();
            left = self.add(Op::Power, left, right);
        }
        left
    }

    fn level10(&mut self) -> i32 {
        if !self.enter() {
            return -1;
        }
        let result;
        if self.take_symbol("-") {
            let operand = self.level10();
            result = self.add(Op::Neg, operand, -1);
        } else if self.take_symbol("+") {
            result = self.level10();
        } else {
            let mut r = self.primary();
            while !self.failed {
                if self.take_symbol("!") {
                    r = self.add(Op::Factorial, r, -1);
                } else if self.take_symbol("%") {
                    r = self.add(Op::Percent, r, -1);
                } else if self.take_word("in") {
                    let operand = self.primary();
                    r = self.add(Op::Equal, r, operand);
                } else {
                    break;
                }
            }
            result = r;
        }
        self.depth -= 1;
        result
    }

    fn primary(&mut self) -> i32 {
        if self.failed {
            return -1;
        }
        if self.pos >= self.tokens.len() {
            let at = self.text.len();
            self.fail("Syntax error: function or operand has too few arguments", at);
            return -1;
        }
        let t = self.tokens[self.pos].clone();
        if t.kind == TokenKind::Number {
            self.pos += 1;
            let n = self.add(Op::Number, -1, -1);
            self.nodes[n as usize].value = t.value;
            return n;
        }
        if self.is_symbol_t(&t, "(") {
            self.pos += 1;
            let inner = self.level70();
            if !self.failed && !self.take_symbol(")") {
                let msg = if self.pos < self.tokens.len() {
                    "Syntax error"
                } else {
                    "Syntax error: function or operand has too few arguments"
                };
                let at = self.here_at();
                self.fail(msg, at);
            }
            return inner;
        }
        if t.kind == TokenKind::Name {
            if t.lower == "input" {
                self.pos += 1;
                return self.add(Op::Input, -1, -1);
            }
            if t.lower == "pi" {
                self.pos += 1;
                let n = self.add(Op::Number, -1, -1);
                self.nodes[n as usize].value = PI;
                return n;
            }
            if let Some(f) = find_function(&t.lower) {
                self.pos += 1;
                return self.call(f, t.at);
            }
        }
        // an operator where an operand belongs ("Input*", "*2", "(,)")
        self.fail("Syntax error: function or operand has too few arguments", t.at);
        -1
    }

    fn call(&mut self, f: &'static Function, name_at: usize) -> i32 {
        let mut args = [-1i32; 3];
        let mut count = 0i32;
        if self.take_symbol("(") && !self.take_symbol(")") {
            while !self.failed {
                let a = self.level70();
                if count < 3 {
                    args[count as usize] = a;
                }
                count += 1;
                if self.take_symbol(",") {
                    continue;
                }
                if !self.take_symbol(")") {
                    let at = self.here_at();
                    self.fail("Syntax error", at);
                }
                break;
            }
        }
        if self.failed {
            return -1;
        }
        if count < f.arity {
            self.fail("Syntax error: function or operand has too few arguments", name_at);
            return -1;
        }
        if count > f.arity {
            self.fail("Too many arguments", name_at);
            return -1;
        }
        let n = self.add(Op::Call, -1, -1);
        let idx = FUNCTIONS.iter().position(|x| x.name == f.name).unwrap();
        self.nodes[n as usize].function = Some(idx);
        self.nodes[n as usize].args = args;
        n
    }
}

fn single_spaced(s: &str) -> String {
    // ("2 " + " two space ..." reads with one space)
    let mut out = String::new();
    for c in s.chars() {
        if !(c == ' ' && !out.is_empty() && out.ends_with(' ')) {
            out.push(c);
        }
    }
    out
}

/// Is this text FL's default mapping (empty, or the single word Input)?
pub fn is_default_mapping(text: &str) -> bool {
    let t = lower(trimmed(text));
    t.is_empty() || t == "input"
}

#[derive(Clone, Default)]
pub struct Formula {
    program: Option<Program>,
}

impl Formula {
    /// Compiles `text`. On a mistake the result is the default mapping, `error` says what is wrong and
    /// `error_at` is the 0-based character where it was noticed (-1 when the text compiled, -2 for the
    /// default mapping, as FL reports).
    pub fn compile(text: &str) -> (Self, String, i32) {
        let mut formula = Formula::default();
        if is_default_mapping(text) {
            return (formula, String::new(), -2);
        }
        let mut parser = Parser::new(text);
        let root = parser.parse();
        if parser.failed || root < 0 {
            let error_at = parser.error_at.max(0) as i32;
            return (formula, parser.message.clone(), error_at);
        }
        formula.program = Some(Program { nodes: std::mem::take(&mut parser.nodes), root });
        (formula, String::new(), -1)
    }

    pub fn is_default(&self) -> bool {
        self.program.is_none()
    }

    /// The expression's value for this input (the input itself for the default mapping).
    pub fn evaluate(&self, input: f64) -> f64 {
        match &self.program {
            None => input,
            Some(p) => p.run(p.root, input),
        }
    }

    /// The control's position: evaluate(), limited to 0…1 (not-a-number gives 0).
    pub fn map(&self, input: f32) -> f32 {
        let v = self.evaluate(input as f64);
        if v.is_nan() {
            return 0.0;
        }
        v.clamp(0.0, 1.0) as f32
    }
}

/// FL's Tension(x, t): x bent towards the top (t > 0) or the bottom (t < 0); t = 0 leaves x alone.
pub fn tension(x: f64, t: f64) -> f64 {
    if t == 0.0 {
        return x;
    }
    if t < 0.0 {
        let amount = -t;
        return ((x * (amount + 1.0).ln()).exp() - 1.0) / amount;
    }
    (t - (((1.0 - x) * (t + 1.0).ln()).exp() - 1.0)) / t
}

/// The formula presets of FL's FormulaMenu, in its order. `header` rows are the menu's section titles;
/// `separator_before` marks a dividing line above the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    pub formula: Option<&'static str>, // None = a section title
    pub separator_before: bool,
}

pub fn presets() -> &'static [Preset] {
    &[
        Preset { name: "Linear (absolute)", formula: None, separator_before: false },
        Preset { name: "Default", formula: Some("Input"), separator_before: false },
        Preset { name: "Inverted", formula: Some("1-Input"), separator_before: false },
        Preset { name: "Log scale", formula: Some("Tension(Input,10)"), separator_before: true },
        Preset { name: "Inverted log scale", formula: Some("Tension(Input,-10)"), separator_before: false },
        Preset { name: "Switch", formula: Some("Round(Input)"), separator_before: true },
        Preset { name: "Steppy", formula: Some("Int(Input*9)/8"), separator_before: false },
        Preset { name: "Steppy (cents to semitones)", formula: Some("Int(Input*25)/24"), separator_before: false },
        Preset { name: "First half", formula: Some("Input*0.5"), separator_before: true },
        Preset { name: "Last half", formula: Some("Input*0.5+0.5"), separator_before: false },
        Preset {
            name: "Center dead zone (small)",
            formula: Some("Min(Input*1.1,0.5)+Max(Input*1.1,0.6)-0.6"),
            separator_before: true,
        },
        Preset {
            name: "Center dead zone (large)",
            formula: Some("Min(Input*1.3,0.5)+Max(Input*1.3,0.8)-0.8"),
            separator_before: false,
        },
        Preset { name: "MIDI CC centered around 63", formula: Some("Input*1.00793650794"), separator_before: true },
        Preset { name: "MIDI CC centered around 64", formula: Some("Input*0.9921875"), separator_before: false },
        Preset { name: "Incremental (relative)", formula: None, separator_before: false },
        Preset { name: "Default increment", formula: Some("Input"), separator_before: false },
        Preset { name: "Inverted increment", formula: Some("-Input"), separator_before: false },
        Preset { name: "4x smaller increment", formula: Some("Input*0.25"), separator_before: true },
        Preset { name: "2x smaller increment", formula: Some("Input*0.5"), separator_before: false },
        Preset { name: "2x bigger increment", formula: Some("Input*2"), separator_before: false },
        Preset { name: "4x bigger increment", formula: Some("Input*4"), separator_before: false },
        Preset { name: "1/50 increment", formula: Some("0.02"), separator_before: true },
        Preset { name: "1/20 increment", formula: Some("0.05"), separator_before: false },
        Preset { name: "1/10 increment", formula: Some("0.1"), separator_before: false },
        Preset { name: "Force boolean", formula: Some("Ceil(Input)"), separator_before: true },
        Preset { name: "Special", formula: None, separator_before: false },
        Preset {
            name: "Launchpad XY - X",
            formula: Some("(Frac(Input*7.875+0.001)-0.001)*1.142857142857143"),
            separator_before: false,
        },
        Preset { name: "Launchpad XY - Y", formula: Some("Int(Input*8)*0.14285714285714285"), separator_before: false },
    ]
}

// FL's smoothing slider (SmoothSpeedWheel, -1024…1024, default 469): the time in milliseconds its hint shows, and
// the filter's number of poles (1 for negative positions, 3 for positive ones). Position 0 = no smoothing.
pub const SMOOTHING_MIN: i32 = -1024;
pub const SMOOTHING_MAX: i32 = 1024;
pub const SMOOTHING_DEFAULT: i32 = 469;

pub fn smoothing_ms(position: i32) -> f64 {
    let p = (position as i64).unsigned_abs().min(SMOOTHING_MAX as u64) as f64;
    ((p / 1024.0 * 11f64.ln()).exp() - 1.0) * 100.0
}

pub fn smoothing_poles(position: i32) -> i32 {
    if position > 0 { 3 } else { 1 }
}

/// A link's smoothing filter: `poles` equal one-pole low-passes in a row, each with the time constant time / poles.
#[derive(Clone, Copy, Debug, Default)]
pub struct Smoother {
    pub stage: [f64; 3],
    pub started: bool,
}

impl Smoother {
    /// Moves towards `target` over `elapsed_ms`; returns the smoothed position.
    pub fn step(&mut self, target: f32, elapsed_ms: f64, position: i32) -> f32 {
        let poles = smoothing_poles(position);
        let time = smoothing_ms(position);
        if !self.started || time <= 0.0 {
            self.stage = [target as f64; 3];
            self.started = true;
            return target;
        }
        let k = 1.0 - (-elapsed_ms.max(0.0) * poles as f64 / time).exp();
        let mut input = target as f64;
        for i in 0..poles as usize {
            self.stage[i] += (input - self.stage[i]) * k;
            input = self.stage[i];
        }
        for i in poles as usize..3 {
            self.stage[i] = input;
        }
        input as f32
    }

    pub fn settled(&self, target: f32) -> bool {
        self.started && (self.stage[2] - target as f64).abs() < 0.0005
    }
}

// FL's link "Mode" (NoteLinkModeBox "How to treat a note or button link": Default / Hold / Latch / Inc / Stay;
// round 190cs, docs/analise/REA_rodada190bt.md section 7). The mode is stored in the link's flags and read by FL's
// link dispatcher [H 0xfdaec0]: Default and Hold pass every event on as it is (a note: velocity / 127 while held,
// 0 on its release); Latch, Inc and Stay act on presses only (an input above 0) and ignore releases. Latch switches
// to whichever of f(0) and f(1) is farther from the control's position; Inc adds f(resolution) [H 0x1051370]; Stay
// sets f(input).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum LinkMode {
    Standard = 0, // "Default": "Preserve controller default mode"
    Hold,         // "Hold to keep at velocity"
    Latch,        // "Press again to switch"
    Inc,          // "Increment value"
    Stay,         // "Keep at velocity"
}

pub const LINK_MODE_COUNT: i32 = 5;
// The increment an event carries unless its device says otherwise: FL's event record starts at 1/128 [H 0xfd82b0].
pub const INCREMENT_RESOLUTION: f64 = 1.0 / 128.0;

/// What one event does to the linked control: `input` 0...1 (a controller's position, a note's velocity / 127,
/// 0 for a release); `current` the control's position now. Nothing = the event is ignored. The result is limited
/// to 0...1.
pub fn link_mode_value(mode: i32, formula: &Formula, input: f32, current: f32) -> Option<f32> {
    if link_mode_is_absolute(mode) {
        return Some(formula.map(input));
    }
    if !(input > 0.0) {
        // (a release, or a button's "off")
        return None;
    }
    let clamp01 = |v: f64| -> f32 {
        if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) as f32 }
    };
    match mode {
        x if x == LinkMode::Latch as i32 => {
            let off = clamp01(formula.evaluate(0.0));
            let on = clamp01(formula.evaluate(1.0));
            // (FL keeps f(1) when both are as far)
            Some(if (current - on).abs() < (current - off).abs() { off } else { on })
        }
        x if x == LinkMode::Inc as i32 => {
            let step = formula.evaluate(INCREMENT_RESOLUTION);
            if step.is_nan() {
                return None;
            }
            Some(clamp01(current as f64 + step))
        }
        // Stay sets f(input); the default passes through
        _ => Some(formula.map(input)),
    }
}

/// Does the mode act on every event (as a plain controller does), or on presses only?
pub fn link_mode_is_absolute(mode: i32) -> bool {
    mode <= LinkMode::Hold as i32 || mode >= LINK_MODE_COUNT
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1.0e-9
    }

    fn value(text: &str, input: impl Into<f64>) -> f64 {
        let (f, _error, at) = Formula::compile(text);
        if at == -1 { f.evaluate(input.into()) } else { -12345.0 }
    }

    // link190bt_default_mapping_is_one_to_one (tests/Link190btTests.inc)
    #[test]
    fn default_mapping_is_one_to_one() {
        for text in ["", "   ", "Input", "input", "INPUT", "  Input  "] {
            let (f, error, at) = Formula::compile(text);
            assert!(f.is_default() && at == -2 && error.is_empty()); // FL: "(default 1:1 mapping)"
            assert!(is_default_mapping(text));
            assert_eq!((f.map(0.25), f.map(0.0), f.map(1.0)), (0.25, 0.0, 1.0));
        }
        assert!(Formula::default().is_default() && Formula::default().evaluate(0.7) == 0.7);
        assert!(!is_default_mapping("1-Input") && !is_default_mapping("Input*1"));
    }

    // link190bt_formula_presets_are_fls_and_all_compile
    #[test]
    fn formula_presets_are_fls_and_all_compile() {
        let list = presets();
        let mut formulas = 0;
        let mut headers = 0;
        for p in list {
            let Some(text) = p.formula else {
                headers += 1;
                continue;
            };
            formulas += 1;
            let (_f, error, at) = Formula::compile(text);
            assert!(at == -1 || at == -2); // (the two "Input" presets are the default mapping)
            assert!(error.is_empty());
        }
        assert_eq!((headers, formulas), (3, 25)); // FL's FormulaMenu
        assert_eq!(list[0].name, "Linear (absolute)");
        assert_eq!((list[1].name, list[1].formula), ("Default", Some("Input")));
        let last = list.last().unwrap();
        assert_eq!(last.name, "Launchpad XY - Y");
        assert_eq!(last.formula, Some("Int(Input*8)*0.14285714285714285"));
    }

    // link190bt_preset_formulas_give_fls_curves
    #[test]
    fn preset_formulas_give_fls_curves() {
        assert!(close(value("1-Input", 0.25), 0.75)); // Inverted
        assert!(close(value("Round(Input)", 0.49), 0.0) && close(value("Round(Input)", 0.51), 1.0)); // Switch
        assert!(close(value("Round(Input)", 0.5), 0.0)); // (FL rounds halves to the even number)
        assert!(close(value("Round(Input*3)", 0.5), 2.0)); // 1.5 -> 2
        assert!(close(value("Int(Input*9)/8", 0.5), 0.5)); // Steppy: 9 steps of 1/8
        assert!(close(value("Int(Input*9)/8", 0.99), 1.0) && close(value("Int(Input*9)/8", 0.1), 0.0));
        assert!(close(value("Int(Input*25)/24", 0.5), 12.0 / 24.0)); // cents to semitones
        assert!(close(value("Input*0.5", 1.0), 0.5) && close(value("Input*0.5+0.5", 0.0), 0.5)); // First / Last half
        // Center dead zone (small): flat at 0.5 around the centre, 0 at the bottom, 1 at the top
        let small = "Min(Input*1.1,0.5)+Max(Input*1.1,0.6)-0.6";
        assert!(close(value(small, 0.0), 0.0) && close(value(small, 0.5), 0.5) && close(value(small, 0.48), 0.5) && close(value(small, 1.0), 1.0));
        let large = "Min(Input*1.3,0.5)+Max(Input*1.3,0.8)-0.8";
        assert!(close(value(large, 0.0), 0.0) && close(value(large, 0.45), 0.5) && close(value(large, 0.6), 0.5) && close(value(large, 1.0), 1.0));
        assert!(close(value("Input*1.00793650794", 63.0 / 127.0), 0.5)); // MIDI CC centered around 63
        assert!(close(value("Input*0.9921875", 64.0 / 127.0), 0.5)); // ... around 64
        assert!(close(value("-Input", 0.25), -0.25) && close(value("Input*4", 0.25), 1.0) && close(value("0.02", 0.9), 0.02));
        assert!(close(value("Ceil(Input)", 0.0), 0.0) && close(value("Ceil(Input)", 0.01), 1.0)); // Force boolean
        assert!(close(value("Int(Input*8)*0.14285714285714285", 1.0), 8.0 / 7.0));
        assert!((value("(Frac(Input*7.875+0.001)-0.001)*1.142857142857143", 0.0)).abs() <= 1.0e-12);

        // what the control gets: the result limited to 0...1
        let (f, _e, _at) = Formula::compile("Input*4-1");
        assert_eq!(f.map(0.0), 0.0);
        assert_eq!(f.map(1.0), 1.0);
        assert!((f.map(0.375) - 0.5).abs() < 1.0e-6);
        assert_eq!(Formula::compile("Ln(Input-1)").0.map(0.5), 0.0); // (not a number: the bottom)
    }

    // link190bt_tension_is_fls_curve
    #[test]
    fn tension_is_fls_curve() {
        assert_eq!(tension(0.3, 0.0), 0.3);
        // t > 0 ("Log scale", Tension(Input,10)): fast at the bottom; 1 - (11^(1-x) - 1) / 10
        assert!(close(tension(0.0, 10.0), 0.0) && close(tension(1.0, 10.0), 1.0));
        assert!((tension(0.5, 10.0) - (1.0 - (11f64.sqrt() - 1.0) / 10.0)).abs() <= 1.0e-12);
        // t < 0 ("Inverted log scale"): slow at the bottom; (11^x - 1) / 10
        assert!(close(tension(0.0, -10.0), 0.0) && close(tension(1.0, -10.0), 1.0));
        assert!((tension(0.5, -10.0) - ((11f64.sqrt() - 1.0) / 10.0)).abs() <= 1.0e-12);
        assert!(tension(0.5, 10.0) > 0.5 && tension(0.5, -10.0) < 0.5);
        assert!(close(value("Tension(Input,10)", 0.5), tension(0.5, 10.0)));
        assert!(close(value("tension(input,-10)", 0.5), tension(0.5, -10.0))); // (any letter case)
    }

    // link190bt_formula_functions
    #[test]
    fn formula_functions() {
        // FL's own additions
        assert!(close(value("Min(Input,0.3)", 0.5), 0.3) && close(value("Max(Input,0.3)", 0.5), 0.5));
        assert!(close(value("Int(-1.7)", 0), -1.0) && close(value("Frac(2.75)", 0), 0.75) && close(value("Frac(-2.75)", 0), -0.75));
        assert!(close(value("IfE(Input,0.5)", 0.5), 1.0) && close(value("IfE(Input,0.5)", 0.4), 0.0));
        assert!(close(value("IfL(Input,0.5)", 0.4), 1.0) && close(value("IfL(Input,0.5)", 0.5), 0.0));
        assert!(close(value("IfG(Input,0.5)", 0.6), 1.0) && close(value("IfG(Input,0.5)", 0.5), 0.0));
        assert!(close(value("IfLE(Input,0.5)", 0.5), 1.0) && close(value("IfLE(Input,0.5)", 0.6), 0.0));
        assert!(close(value("IfGE(Input,0.5)", 0.5), 1.0) && close(value("IfGE(Input,0.5)", 0.4), 0.0));
        assert!(close(value("Case(IfG(Input,0.5),0.9,0.1)", 0.7), 0.9) && close(value("Case(IfG(Input,0.5),0.9,0.1)", 0.2), 0.1));
        assert!(close(value("Sum(Input,0.25)", 0.5), 0.75) && close(value("Neg(Input)", 0.5), -0.5));
        assert!(close(value("Log2(8)", 0), 3.0) && close(value("Tg(0)", 0), 0.0) && close(value("ArcTg(0)", 0), 0.0));
        assert!(close(value("Sec(0)", 0), 1.0) && close(value("CoSec(pi/2)", 0), 1.0) && close(value("CTg(pi/4)", 0), 1.0));
        let r = value("Rand()", 0);
        let seeded = value("SeededRand(Input)", 0.3);
        assert!((0.0..1.0).contains(&r) && (0.0..1.0).contains(&seeded) && close(seeded, value("SeededRand(Input)", 0.3)));
        // the general set
        assert!(close(value("sqr(Input)", 0.5), 0.25) && close(value("sqrt(Input)", 0.25), 0.5) && close(value("abs(Input-1)", 0.25), 0.75));
        assert!(close(value("power(Input,2)", 0.5), 0.25) && close(value("pow(2,3)", 0), 8.0) && close(value("exp(ln(Input))", 0.4), 0.4));
        assert!(close(value("floor(2.7)+ceil(2.2)+trunc(-2.7)", 0), 3.0) && close(value("log10(1000)", 0), 3.0));
        assert!(close(value("sin(pi/2)", 0), 1.0) && close(value("cos(0)", 0), 1.0) && close(value("if(Input>0.5,1,0)", 0.6), 1.0));
        // operators: the usual precedence, brackets, powers, comparisons, numbers
        assert!(close(value("1+2*3", 0), 7.0) && close(value("(1+2)*3", 0), 9.0) && close(value("2^3", 0), 8.0) && close(value("-Input+1", 0.25), 0.75));
        assert!(close(value("7 div 2", 0), 3.0) && close(value("7 mod 2", 0), 1.0) && close(value("1e-1 + .5 + $10", 0), 16.6));
        assert!(close(value("Input >= 0.5", 0.5), 1.0) && close(value("Input <> 0.5", 0.5), 0.0) && close(value("not (Input < 0.5)", 0.2), 0.0));
        // round 190cs extras (Inter/InternoSwap/Fold/Warp/Map, factorial, postfix)
        assert!(close(value("Inter(Input,0.2,0.8)", 0.5), 1.0) && close(value("Inter(Input,0.2,0.8)", 0.9), 0.0));
        assert!(close(value("InterNoSwap(Input,0.8,0.2)", 0.5), 0.0));
        assert!(close(value("Fold(Input)", 0.0), 0.0) && close(value("Fold(Input)", 1.0), 1.0) && close(value("Fold(Input)", 2.0), 0.0));
        assert!(close(value("Map(Input,10,20)", 0.5), 15.0));
        assert!(close(value("5!", 0), 120.0) && close(value("50%", 0), 0.5));
        assert!(close(value("Input in 0.5", 0.5), 1.0));
    }

    // link190bt_formula_mistakes_are_reported
    #[test]
    fn formula_mistakes_are_reported() {
        let wrong = |text: &str, expected_at: i32| {
            let (f, error, at) = Formula::compile(text);
            // a formula that does not compile maps 1:1, says why and where
            f.is_default() && !error.is_empty() && at >= 0 && (expected_at < 0 || at == expected_at) && f.map(0.3) == 0.3
        };
        assert!(wrong("Input*", -1));
        assert!(wrong("Min(Input*2,", -1));
        assert!(wrong("Min(Input)", 0)); // two values expected
        assert!(wrong("Tension(Input,1,2)", 0));
        assert!(wrong("Foo(Input)", 0)); // unknown name
        assert!(wrong("Inputs", 0));
        assert!(wrong("Input 2", 6));
        assert!(wrong("(Input", -1));
        assert!(wrong("Input)", -1)); // (FL counts the brackets first: "Unequal brackets")
        assert!(wrong("1 + # 2", 4));
        let deep = "(".repeat(5000);
        assert!(wrong(&deep, -1)); // (no crash on absurd nesting)
    }

    // link190bt_smoothing_slider_reads_as_fl
    #[test]
    fn smoothing_slider_reads_as_fl() {
        // the hint's time: (11 ^ (|position| / 1024) - 1) * 100 ms; negative positions 1 pole, positive ones 3 poles
        assert_eq!(smoothing_ms(0), 0.0);
        assert!((smoothing_ms(1024) - 1000.0).abs() < 1.0e-6 && (smoothing_ms(-1024) - 1000.0).abs() < 1.0e-6);
        assert!((smoothing_ms(SMOOTHING_DEFAULT) - 200.0).abs() < 1.0); // FL's default 469: about 200 ms
        assert_eq!(smoothing_poles(SMOOTHING_DEFAULT), 3);
        assert_eq!(smoothing_poles(-300), 1);

        // the filter: starts where the control is, walks to the target, arrives
        for position in [469, -469] {
            let mut s = Smoother::default();
            assert_eq!(s.step(0.2, 0.0, position), 0.2); // (the first call sets where it starts)
            let mut last = 0.2f32;
            let mut rising = true;
            for _ in 0..400 {
                if s.settled(1.0) {
                    break;
                }
                let v = s.step(1.0, 33.3, position);
                rising = rising && v >= last && v <= 1.0;
                last = v;
            }
            assert!(rising && s.settled(1.0) && last > 0.999);
            let mut fast = Smoother::default();
            let mut slow = Smoother::default();
            fast.step(0.0, 0.0, 100);
            slow.step(0.0, 0.0, 900);
            assert!(fast.step(1.0, 33.3, 100) > slow.step(1.0, 33.3, 900));
        }
    }

    #[test]
    fn link_modes() {
        let (f, _e, _at) = Formula::compile("Input*2");
        // absolute modes pass every event on
        assert_eq!(link_mode_value(0, &f, 0.0, 0.9), Some(0.0));
        assert_eq!(link_mode_value(1, &f, 0.25, 0.9), Some(0.5));
        assert!(link_mode_is_absolute(0) && link_mode_is_absolute(1) && !link_mode_is_absolute(2));
        assert!(!link_mode_is_absolute(LinkMode::Inc as i32) && !link_mode_is_absolute(LinkMode::Stay as i32));
        assert!(link_mode_is_absolute(5) && link_mode_is_absolute(-1));
        // presses only for latch/inc/stay
        assert_eq!(link_mode_value(2, &f, 0.0, 0.5), None);
        assert_eq!(link_mode_value(4, &f, 0.0, 0.5), None);
        // latch: whichever of f(0), f(1) is farther; tie keeps f(1)
        assert_eq!(link_mode_value(2, &f, 0.5, 0.1), Some(1.0));
        assert_eq!(link_mode_value(2, &f, 0.5, 0.9), Some(0.0));
        assert_eq!(link_mode_value(2, &f, 0.5, 0.5), Some(1.0));
        // inc adds f(1/128)
        assert!((link_mode_value(3, &f, 0.5, 0.4).unwrap() - (0.4 + 2.0 / 128.0)).abs() < 1.0e-6);
        // stay sets f(input)
        assert_eq!(link_mode_value(4, &f, 0.25, 0.9), Some(0.5));
    }
}
