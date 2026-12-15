//! JUCE `ValueTree` binary stream compatibility (`engine/SandboxShared.h`'s `encode`, JUCE's
//! `ValueTree::writeToStream` / `readFromStream` and `var::writeToStream` / `readFromStream`).
//!
//! The C++ parent and child exchange `juce::ValueTree`s over the pipe: a NUL-terminated type name, a
//! compressed property count, each property as a NUL-terminated name plus a `var` (marker byte and payload),
//! a compressed child count and the children recursively. A Rust process that wants to talk to a C++ LYNX
//! (or the C++ LYNX to a Rust bridge) has to write and read exactly those bytes.
//!
//! [`Tree`] keeps properties in insertion order like JUCE's `NamedValueSet`, so a decoded C++ stream
//! re-encodes to the same bytes. JUCE 8.0.4's stream primitives are reproduced: `writeString` (raw UTF-8 and
//! a NUL, no length), `writeCompressedInt` (a length byte with 0x80 for a negative value, then the
//! little-endian magnitude), `writeInt` / `writeInt64` / `writeDouble` (little-endian) and the `var`
//! markers (int, bool, double, string, int64, array, binary, undefined).

/// One `juce::var` value, including the types the sandbox protocol never uses but JUCE can write.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `var()`: `voidWriteToStream` writes only a zero length.
    Void,
    Bool(bool),
    Int(i64),
    /// A `var` that was an int64, even when the number also fits an int (JUCE keeps the two types
    /// apart, so a decoded stream re-encodes with the same marker).
    Int64(i64),
    Double(f64),
    String(String),
    Binary(Vec<u8>),
    Array(Vec<Value>),
    /// `var::undefined()`.
    Undefined,
}

impl Value {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(v) | Value::Int64(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Double(v) => Some(*v),
            Value::Int(v) | Value::Int64(v) => Some(*v as f64),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(v) => Some(v),
            _ => None,
        }
    }

    /// JUCE `var::toInt` (the VariantType `toInt` handler for the value's type): every type
    /// answers - a double truncates toward zero (out-of-range saturates here where C++ casts are
    /// undefined), a bool is 1/0, a string is `atoi`, and void/undefined/binary/array are 0.
    /// Unlike [`Value::as_int`], this never fails: it is the conversion the C++ reads properties
    /// with (`(int) info["..." ]`, `(bool) info["ok"]`).
    pub fn to_int(&self) -> i32 {
        match self {
            Value::Int(v) | Value::Int64(v) => *v as i32,
            Value::Double(v) => *v as i32,
            Value::Bool(v) => i32::from(*v),
            Value::String(v) => juce_atoi(v),
            _ => 0,
        }
    }

    /// JUCE `var::toInt64`: as [`Value::to_int`] but through `atoll` for strings and the full
    /// 64-bit range for numbers.
    pub fn to_int64(&self) -> i64 {
        match self {
            Value::Int(v) | Value::Int64(v) => *v,
            Value::Double(v) => *v as i64,
            Value::Bool(v) => i64::from(*v),
            Value::String(v) => juce_atoll(v),
            _ => 0,
        }
    }

    /// JUCE `var::toDouble`: numbers widen, a bool is 1.0/0.0, a string is JUCE's own
    /// `readDoubleValue` parse (see `juce_read_double`), and the rest are 0.0.
    pub fn to_double(&self) -> f64 {
        match self {
            Value::Int(v) | Value::Int64(v) => *v as f64,
            Value::Double(v) => *v,
            Value::Bool(v) => f64::from(*v),
            Value::String(v) => juce_read_double(v),
            _ => 0.0,
        }
    }

    /// JUCE `var::toBool`: numbers are `!= 0` (a double by `== 0.0`, so NaN is true), a string is
    /// true when `atoi` of it is nonzero or its trim equals "true"/"yes" ignoring case, an array
    /// is always true (a non-null object), and void/undefined/binary are false.
    pub fn to_bool(&self) -> bool {
        match self {
            Value::Bool(v) => *v,
            Value::Int(v) | Value::Int64(v) => *v != 0,
            Value::Double(v) => *v != 0.0,
            Value::String(v) => {
                juce_atoi(v) != 0 || juce_trimmed_equals_word(v, "true") || juce_trimmed_equals_word(v, "yes")
            }
            Value::Array(_) => true,
            _ => false,
        }
    }

    /// JUCE `var::toString` (the `toString` handler): void is empty, undefined is "undefined",
    /// a bool is "1"/"0" (a character, not a word), numbers are decimal (a double via
    /// `serialiseDouble`), a binary is its `MemoryBlock` base64 (`"<size>.<data>"`, unpadded),
    /// and an array is "[Array]".
    pub fn to_string(&self) -> String {
        match self {
            Value::Void => String::new(),
            Value::Undefined => "undefined".to_owned(),
            Value::Bool(v) => if *v { "1" } else { "0" }.to_owned(),
            Value::Int(v) => (*v as i32).to_string(),
            Value::Int64(v) => v.to_string(),
            Value::Double(v) => serialise_double(*v),
            Value::String(v) => v.clone(),
            Value::Binary(v) => juce_memory_block_base64(v),
            Value::Array(_) => "[Array]".to_owned(),
        }
    }
}

/// JUCE's whitespace for its char-based parsing (`CharacterFunctions::isWhitespace`): the space
/// ' ' and the characters 9..=13.
fn juce_is_space(c: u8) -> bool {
    c == b' ' || (9..=13).contains(&c)
}

fn juce_trimmed_equals_word(text: &str, word: &str) -> bool {
    let trimmed = text.trim_matches(|c: char| c == ' ' || ('\t'..='\r').contains(&c));
    trimmed.eq_ignore_ascii_case(word)
}

/// `String::getIntValue` for UTF-8 text is `atoi`: leading whitespace, an optional sign, then
/// digits until the first non-digit (no digits is 0). Accumulation wraps in 32 bits, matching
/// `(int) strtol` for everything the wide result can hold.
fn juce_atoi(text: &str) -> i32 {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() && juce_is_space(bytes[i]) {
        i += 1;
    }
    let negative = bytes.get(i) == Some(&b'-');
    if matches!(bytes.get(i), Some(b'-') | Some(b'+')) {
        i += 1;
    }
    let mut value: u32 = 0;
    while let Some(&c) = bytes.get(i) {
        if !c.is_ascii_digit() {
            break;
        }
        value = value.wrapping_mul(10).wrapping_add(u32::from(c - b'0'));
        i += 1;
    }
    if negative { value.wrapping_neg() as i32 } else { value as i32 }
}

/// `String::getLargeIntValue` for UTF-8 text is `atoll`: as `atoi` but saturating at the int64
/// limits (which is what `strtoll` does on overflow).
fn juce_atoll(text: &str) -> i64 {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() && juce_is_space(bytes[i]) {
        i += 1;
    }
    let negative = bytes.get(i) == Some(&b'-');
    if matches!(bytes.get(i), Some(b'-') | Some(b'+')) {
        i += 1;
    }
    let limit: u64 = if negative { 1u64 << 63 } else { i64::MAX as u64 };
    let mut value: u64 = 0;
    while let Some(&c) = bytes.get(i) {
        if !c.is_ascii_digit() {
            break;
        }
        value = value.saturating_mul(10).saturating_add(u64::from(c - b'0')).min(limit);
        i += 1;
    }
    if negative {
        if value == 1u64 << 63 { i64::MIN } else { -(value as i64) }
    } else {
        value as i64
    }
}

/// `CharacterFunctions::readDoubleValue`: JUCE does not hand the text to `strtod` directly - it
/// rebuilds a normalized buffer first (the sign, at most 18 significant digits with surplus
/// integer digits folded into the exponent, leading integer zeros dropped, the decimal point
/// where the input put it, a three-digit exponent), recognises a leading "nan"/"inf" word
/// itself (a nan is positive whatever the sign), answers 0.0 when there are no digits at all,
/// and stops at exponents past the double range. The buffer is then parsed here.
fn juce_read_double(text: &str) -> f64 {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() && juce_is_space(bytes[i]) {
        i += 1;
    }
    let mut negative = false;
    match bytes.get(i) {
        Some(b'-') => {
            negative = true;
            i += 1;
        }
        Some(b'+') => i += 1,
        _ => {}
    }
    match bytes.get(i) {
        Some(b'n' | b'N') => {
            let is_nan_word = matches!(bytes.get(i + 1), Some(b'a' | b'A')) && matches!(bytes.get(i + 2), Some(b'n' | b'N'));
            return if is_nan_word { f64::NAN } else { 0.0 };
        }
        Some(b'i' | b'I') => {
            let is_inf_word = matches!(bytes.get(i + 1), Some(b'n' | b'N')) && matches!(bytes.get(i + 2), Some(b'f' | b'F'));
            if is_inf_word {
                return if negative { f64::NEG_INFINITY } else { f64::INFINITY };
            }
            return 0.0;
        }
        _ => {}
    }

    const MAX_SIGNIFICANT_DIGITS: usize = 17 + 1;
    let mut buffer: Vec<u8> = Vec::with_capacity(26);
    if negative {
        buffer.push(b'-');
    }
    let mut num_sig_figs = 0usize;
    let mut extra_exponent: i32 = 0;
    let mut decimal_point_found = false;
    let mut leading_zeros = false;
    loop {
        match bytes.get(i) {
            Some(&c) if c.is_ascii_digit() => {
                i += 1;
                let digit = c - b'0';
                if decimal_point_found {
                    if num_sig_figs >= MAX_SIGNIFICANT_DIGITS {
                        continue;
                    }
                } else {
                    if num_sig_figs >= MAX_SIGNIFICANT_DIGITS {
                        extra_exponent += 1;
                        continue;
                    }
                    if num_sig_figs == 0 && digit == 0 {
                        leading_zeros = true;
                        continue;
                    }
                }
                buffer.push(b'0' + digit);
                num_sig_figs += 1;
            }
            Some(b'.') if !decimal_point_found => {
                i += 1;
                buffer.push(b'.');
                decimal_point_found = true;
            }
            _ => break,
        }
    }
    if !leading_zeros && num_sig_figs == 0 {
        return 0.0;
    }

    let write_exponent = |buffer: &mut Vec<u8>, exponent: i32| {
        // JUCE's writeExponentDigits: for a three-digit exponent, exactly three digits
        let abs = exponent.unsigned_abs();
        buffer.push(b'0' + (abs / 100) as u8);
        buffer.push(b'0' + ((abs / 10) % 10) as u8);
        buffer.push(b'0' + (abs % 10) as u8);
    };

    match bytes.get(i) {
        Some(b'e' | b'E') => {
            buffer.push(b'e');
            let mut j = i + 1;
            let mut exponent_positive = true;
            match bytes.get(j) {
                Some(b'-') => {
                    exponent_positive = false;
                    j += 1;
                }
                Some(b'+') => j += 1,
                _ => {}
            }
            let mut exponent: i32 = 0;
            while let Some(&c) = bytes.get(j) {
                if !c.is_ascii_digit() {
                    break;
                }
                j += 1;
                let digit = i32::from(c - b'0');
                if digit != 0 || exponent != 0 {
                    exponent = exponent.saturating_mul(10).saturating_add(digit);
                }
            }
            exponent = extra_exponent + if exponent_positive { exponent } else { -exponent };
            if exponent < 0 {
                // std::numeric_limits<double>::min_exponent10 - 1
                if exponent < -308 {
                    return if negative { -0.0 } else { 0.0 };
                }
                buffer.push(b'-');
                exponent = -exponent;
            } else if exponent > 309 {
                // std::numeric_limits<double>::max_exponent10 + 1
                return if negative { f64::NEG_INFINITY } else { f64::INFINITY };
            }
            write_exponent(&mut buffer, exponent);
        }
        _ if extra_exponent > 0 => {
            buffer.push(b'e');
            write_exponent(&mut buffer, extra_exponent);
        }
        _ => {}
    }

    match std::str::from_utf8(&buffer) {
        Ok(text) => text.parse::<f64>().unwrap_or(if negative { -0.0 } else { 0.0 }),
        Err(_) => 0.0,
    }
}

/// `serialiseDouble` (the double `toString` handler): outside [1e-5, 1e6) it goes through the
/// 15-digit scientific form, an exactly-integral value prints with one decimal, and anything
/// else gets a magnitude-dependent number of decimal places - every form then has its trailing
/// zeros (and a bare dot) trimmed by `reduceLengthOfFloatString`.
fn serialise_double(input: f64) -> String {
    if input.is_nan() {
        return "nan".to_owned();
    }
    if input.is_infinite() {
        return if input < 0.0 { "-inf" } else { "inf" }.to_owned();
    }
    let abs_input = input.abs();
    if abs_input >= 1.0e6 || abs_input <= 1.0e-5 {
        return reduce_length_of_float_string(&ostream_scientific(input, 15));
    }
    let int_input = input as i32;
    if int_input as f64 == input {
        return reduce_length_of_float_string(&format!("{input:.1}"));
    }
    let places = if abs_input < 1.0 {
        if abs_input >= 1.0e-3 {
            if abs_input >= 1.0e-1 { 16 } else if abs_input >= 1.0e-2 { 17 } else { 18 }
        } else if abs_input >= 1.0e-4 {
            19
        } else {
            20
        }
    } else if abs_input < 1.0e3 {
        if abs_input < 1.0e1 { 15 } else if abs_input < 1.0e2 { 14 } else { 13 }
    } else if abs_input < 1.0e4 {
        12
    } else if abs_input < 1.0e5 {
        11
    } else {
        10
    };
    reduce_length_of_float_string(&format!("{input:.places$}"))
}

/// JUCE `String (double, places, true)`: an iostream scientific rendering - one digit, a point,
/// `places` digits, then `e`, a sign and at least two exponent digits. Rust's LowerExp omits the
/// sign and the zero pad, so the exponent is rebuilt here.
fn ostream_scientific(input: f64, places: usize) -> String {
    let rendered = format!("{input:.places$e}");
    match rendered.split_once('e') {
        Some((mantissa, exponent)) => {
            let exponent: i32 = exponent.parse().unwrap_or(0);
            format!("{mantissa}e{}{:02}", if exponent < 0 { "-" } else { "+" }, exponent.abs())
        }
        None => rendered,
    }
}

/// JUCE `reduceLengthOfFloatString`: scanning from the end, trailing zeros (keeping one after a
/// point) and leading zeros in an exponent are cut; a cut exponent that was all zeros vanishes
/// with its `e`. Byte-index port - its inputs are iostream number renderings, pure ASCII.
fn reduce_length_of_float_string(input: &str) -> String {
    let bytes = input.as_bytes();
    let end = bytes.len();
    let mut trim_start = end;
    let mut trim_end = end;
    let mut exp_trim_start = end;
    let mut exp_trim_end = end;
    let mut current = 0u8;
    let mut c = end as i32 - 1;
    while c > 0 {
        let idx = c as usize;
        current = bytes[idx];
        if current == b'0' && idx + 1 == trim_start {
            trim_start -= 1;
        } else if current == b'.' {
            if trim_start == idx + 1 && trim_start != end && bytes[trim_start] == b'0' {
                trim_start += 1;
            }
            break;
        } else if current == b'e' || current == b'E' {
            let mut c_next = idx + 1;
            if c_next != end {
                if bytes[c_next] == b'-' {
                    c_next += 1;
                }
                exp_trim_start = c_next;
                if c_next != end && bytes[c_next] == b'+' {
                    c_next += 1;
                }
                exp_trim_end = c_next;
            }
            while c_next != end && bytes[c_next] == b'0' {
                c_next += 1;
                exp_trim_end = c_next;
            }
            if exp_trim_end == end {
                exp_trim_start = idx;
            }
            trim_start = idx;
            trim_end = idx;
        }
        c -= 1;
    }
    if (trim_start != trim_end && current == b'.') || exp_trim_start != exp_trim_end {
        if trim_start == trim_end {
            return format!("{}{}", &input[..exp_trim_start], &input[exp_trim_end..]);
        }
        if exp_trim_start == exp_trim_end {
            return format!("{}{}", &input[..trim_start], &input[trim_end..]);
        }
        if trim_end == exp_trim_start {
            return format!("{}{}", &input[..trim_start], &input[exp_trim_end..]);
        }
        return format!("{}{}{}", &input[..trim_start], &input[trim_end..exp_trim_start], &input[exp_trim_end..]);
    }
    input.to_owned()
}

/// `MemoryBlock::toBase64Encoding`: `"<size>."` followed by the unpadded base64 of the block
/// (six bits at a time, MSB first, the tail zero-padded).
fn juce_memory_block_base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let num_chars = ((data.len() << 3) + 5) / 6;
    let mut out = String::with_capacity(data.len() + 8);
    out.push_str(&data.len().to_string());
    out.push('.');
    let mut acc: u32 = 0;
    let mut nbits: u32 = 0;
    let mut produced = 0;
    let mut next = data.iter();
    while produced < num_chars {
        if nbits < 6 {
            acc = (acc << 8) | u32::from(*next.next().unwrap_or(&0));
            nbits += 8;
        }
        nbits -= 6;
        out.push(TABLE[((acc >> nbits) & 0x3f) as usize] as char);
        acc &= (1u32 << nbits) - 1;
        produced += 1;
    }
    out
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}

impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Value::Int(v as i64)
    }
}

impl From<i64> for Value {
    fn from(v: i64) -> Self {
        // JUCE's var holds an int when it fits, an int64 otherwise (the stream's marker follows)
        if i32::try_from(v).is_ok() {
            Value::Int(v)
        } else {
            Value::Int64(v)
        }
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Double(v)
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::String(v.to_owned())
    }
}

impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::String(v)
    }
}

/// One `juce::ValueTree`: a type name, ordered properties and children.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tree {
    pub kind: String,
    properties: Vec<(String, Value)>,
    children: Vec<Tree>,
}

impl Tree {
    pub fn new(kind: impl Into<String>) -> Self {
        Self { kind: kind.into(), properties: Vec::new(), children: Vec::new() }
    }

    pub fn with(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.set(key, value);
        self
    }

    /// Sets a property. An existing one keeps its place (JUCE's `NamedValueSet::set`), a new one goes last.
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<Value>) {
        let key = key.into();
        let value = value.into();
        match self.properties.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => *v = value,
            None => self.properties.push((key, value)),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.properties.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(Value::as_bool)
    }

    pub fn get_int(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(Value::as_int)
    }

    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Value::as_f64)
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }

    /// The properties in stream order.
    pub fn properties(&self) -> &[(String, Value)] {
        &self.properties
    }

    pub fn children(&self) -> &[Tree] {
        &self.children
    }

    pub fn append_child(&mut self, child: Tree) {
        self.children.push(child);
    }

    pub fn child_with_name(&self, kind: &str) -> Option<&Tree> {
        self.children.iter().find(|c| c.kind == kind)
    }

    /// `ValueTree::writeToStream` (`SharedObject::writeObjectToStream`): the C++ bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_tree(&mut out, self);
        out
    }

    /// `ValueTree::readFromData`; `None` for truncated or corrupt data, a bad nesting depth, or bytes after
    /// the tree (JUCE would ignore those; the pipe never carries them).
    pub fn decode(data: &[u8]) -> Option<Tree> {
        let mut reader = Reader { data, at: 0 };
        let tree = read_tree(&mut reader, 0)?;
        (reader.at == data.len()).then_some(tree)
    }
}

/// JUCE 8.0.4's `ValueTreeStreamLimits::maxNestingDepth`.
pub const MAX_DEPTH: usize = 256;

// var stream markers (juce_Variant.cpp)
const VAR_INT: u8 = 1;
const VAR_BOOL_TRUE: u8 = 2;
const VAR_BOOL_FALSE: u8 = 3;
const VAR_DOUBLE: u8 = 4;
const VAR_STRING: u8 = 5;
const VAR_INT64: u8 = 6;
const VAR_ARRAY: u8 = 7;
const VAR_BINARY: u8 = 8;
const VAR_UNDEFINED: u8 = 9;

/// `OutputStream::writeString`: UTF-8 bytes and a NUL.
fn write_str(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(text.as_bytes());
    out.push(0);
}

/// `OutputStream::writeCompressedInt`: one length byte (0x80 for a negative value) then the little-endian
/// magnitude bytes.
fn write_compressed_int(out: &mut Vec<u8>, value: i32) {
    let mut un = value.unsigned_abs();
    let mut data = [0u8; 5];
    let mut num = 0usize;
    while un > 0 {
        num += 1;
        data[num] = un as u8;
        un >>= 8;
    }
    data[0] = num as u8 | if value < 0 { 0x80 } else { 0 };
    out.extend_from_slice(&data[..=num]);
}

/// `var::writeToStream` for every type.
fn write_value(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Void => write_compressed_int(out, 0),
        Value::Undefined => {
            write_compressed_int(out, 1);
            out.push(VAR_UNDEFINED);
        }
        Value::Bool(true) => {
            write_compressed_int(out, 1);
            out.push(VAR_BOOL_TRUE);
        }
        Value::Bool(false) => {
            write_compressed_int(out, 1);
            out.push(VAR_BOOL_FALSE);
        }
        // a C++ var holds an int as 32 bits; anything wider is an int64 (marker 6)
        Value::Int(v) => match i32::try_from(*v) {
            Ok(small) => {
                write_compressed_int(out, 5);
                out.push(VAR_INT);
                out.extend_from_slice(&small.to_le_bytes());
            }
            Err(_) => {
                write_compressed_int(out, 9);
                out.push(VAR_INT64);
                out.extend_from_slice(&v.to_le_bytes());
            }
        },
        Value::Int64(v) => {
            write_compressed_int(out, 9);
            out.push(VAR_INT64);
            out.extend_from_slice(&v.to_le_bytes());
        }
        Value::Double(v) => {
            write_compressed_int(out, 9);
            out.push(VAR_DOUBLE);
            out.extend_from_slice(&v.to_le_bytes());
        }
        Value::String(s) => {
            // len = UTF-8 bytes + the NUL; the marker is written inside the counted payload
            let len = s.len() + 1;
            write_compressed_int(out, (len + 1) as i32);
            out.push(VAR_STRING);
            write_str(out, s);
        }
        Value::Binary(bytes) => {
            write_compressed_int(out, (bytes.len() + 1) as i32);
            out.push(VAR_BINARY);
            out.extend_from_slice(bytes);
        }
        Value::Array(items) => {
            let mut buffer = Vec::new();
            write_compressed_int(&mut buffer, items.len() as i32);
            for item in items {
                write_value(&mut buffer, item);
            }
            write_compressed_int(out, (buffer.len() + 1) as i32);
            out.push(VAR_ARRAY);
            out.extend_from_slice(&buffer);
        }
    }
}

fn write_tree(out: &mut Vec<u8>, tree: &Tree) {
    write_str(out, &tree.kind);
    write_compressed_int(out, tree.properties.len() as i32);
    for (key, value) in &tree.properties {
        write_str(out, key);
        write_value(out, value);
    }
    write_compressed_int(out, tree.children.len() as i32);
    for child in &tree.children {
        write_tree(out, child);
    }
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let slice = self.data.get(self.at..end)?;
        self.at = end;
        Some(slice)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn i32(&mut self) -> Option<i32> {
        self.take(4).map(|b| i32::from_le_bytes(b.try_into().unwrap()))
    }

    fn i64(&mut self) -> Option<i64> {
        self.take(8).map(|b| i64::from_le_bytes(b.try_into().unwrap()))
    }

    fn f64(&mut self) -> Option<f64> {
        self.take(8).map(|b| f64::from_le_bytes(b.try_into().unwrap()))
    }

    /// `InputStream::readString`: up to and including the NUL.
    fn string(&mut self) -> Option<String> {
        let rest = self.data.get(self.at..)?;
        let len = rest.iter().position(|b| *b == 0)?;
        let text = String::from_utf8(rest[..len].to_vec()).ok()?;
        self.at += len + 1;
        Some(text)
    }

    /// `InputStream::readCompressedInt`.
    fn compressed_int(&mut self) -> Option<i32> {
        let size = self.u8()?;
        if size == 0 {
            return Some(0);
        }
        let num = (size & 0x7f) as usize;
        if num > 4 {
            return None; // corrupt
        }
        let mut bytes = [0u8; 4];
        bytes[..num].copy_from_slice(self.take(num)?);
        let value = i32::from_le_bytes(bytes);
        // JUCE writes the magnitude and sets 0x80 for a negative value; a hostile i32::MIN is wrapped,
        // not panicked on
        Some(if size & 0x80 != 0 { value.wrapping_neg() } else { value })
    }
}

/// `var::readFromStream` for every type.
fn read_value(reader: &mut Reader<'_>) -> Option<Value> {
    let num_bytes = reader.compressed_int()?;
    if num_bytes < 0 {
        return None;
    }
    if num_bytes == 0 {
        return Some(Value::Void);
    }
    let marker = reader.u8()?;
    let payload = (num_bytes as usize).checked_sub(1)?;
    match marker {
        VAR_INT => {
            if payload < 4 {
                return None;
            }
            let v = reader.i32()? as i64;
            reader.take(payload - 4)?;
            Some(Value::Int(v))
        }
        VAR_INT64 => {
            if payload < 8 {
                return None;
            }
            let v = reader.i64()?;
            reader.take(payload - 8)?;
            Some(Value::Int64(v))
        }
        VAR_BOOL_TRUE => {
            reader.take(payload)?;
            Some(Value::Bool(true))
        }
        VAR_BOOL_FALSE => {
            reader.take(payload)?;
            Some(Value::Bool(false))
        }
        VAR_DOUBLE => {
            if payload < 8 {
                return None;
            }
            let v = reader.f64()?;
            reader.take(payload - 8)?;
            Some(Value::Double(v))
        }
        VAR_STRING => {
            let bytes = reader.take(payload)?;
            let len = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
            Some(Value::String(String::from_utf8(bytes[..len].to_vec()).ok()?))
        }
        VAR_BINARY => Some(Value::Binary(reader.take(payload)?.to_vec())),
        VAR_ARRAY => {
            let end = reader.at.checked_add(payload)?;
            let count = reader.compressed_int()?.max(0);
            let mut items = Vec::new();
            for _ in 0..count {
                items.push(read_value(reader)?);
            }
            if reader.at > end {
                return None;
            }
            reader.at = end;
            Some(Value::Array(items))
        }
        VAR_UNDEFINED => {
            reader.take(payload)?;
            Some(Value::Undefined)
        }
        _ => None,
    }
}

fn read_tree(reader: &mut Reader<'_>, depth: usize) -> Option<Tree> {
    if depth > MAX_DEPTH {
        return None;
    }
    let kind = reader.string()?;
    if kind.is_empty() {
        return None; // an invalid tree (JUCE's readFromStream returns {} here)
    }
    let mut tree = Tree::new(kind);
    let property_count = reader.compressed_int()?;
    if property_count < 0 {
        return None;
    }
    for _ in 0..property_count {
        let key = reader.string()?;
        if key.is_empty() {
            return None;
        }
        // JUCE reads into a NamedValueSet: a repeated name replaces the earlier value in place
        tree.set(key, read_value(reader)?);
    }
    let child_count = reader.compressed_int()?;
    if child_count < 0 {
        return None;
    }
    for _ in 0..child_count {
        tree.children.push(read_tree(reader, depth + 1)?);
    }
    Some(tree)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes JUCE writes for a tree, spelled out by hand from the C++ stream primitives.
    #[test]
    fn the_stream_is_juce_byte_for_byte() {
        let tree = Tree::new("ok").with("seq", 7i32).with("ok", true).with("tail", 0.5f64).with("state", "saved");
        let expected: &[u8] = &[
            b'o', b'k', 0, // type name
            1, 4, // compressed 4: 4 properties
            b's', b'e', b'q', 0, // "seq"
            1, 5, 1, 7, 0, 0, 0, // var int: compressed(5), marker 1, 7 little-endian
            b'o', b'k', 0, // "ok"
            1, 1, 2, // var bool: compressed(1), marker true
            b't', b'a', b'i', b'l', 0, // "tail"
            1, 9, 4, 0, 0, 0, 0, 0, 0, 0xe0, 0x3f, // var double: compressed(9), marker 4, 0.5
            b's', b't', b'a', b't', b'e', 0, // "state"
            1, 7, 5, b's', b'a', b'v', b'e', b'd', 0, // var string: compressed(7), marker 5, "saved" + NUL
            0, // no children
        ];
        assert_eq!(tree.encode(), expected);
        assert_eq!(Tree::decode(expected), Some(tree));
    }

    #[test]
    fn properties_keep_their_order() {
        let mut tree = Tree::new("open");
        tree.set("z", 1i32);
        tree.set("a", 2i32);
        tree.set("m", 3i32);
        tree.set("a", 4i32); // replaced in place
        let keys: Vec<&str> = tree.properties().iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["z", "a", "m"]);
        assert_eq!(tree.get_int("a"), Some(4));
        assert_eq!(Tree::decode(&tree.encode()).unwrap(), tree);
    }

    #[test]
    fn children_round_trip() {
        let mut params = Tree::new("params");
        for i in 0..3 {
            params.append_child(Tree::new("p").with("name", format!("p{i}")).with("value", i as f64));
        }
        let mut opened = Tree::new("opened").with("ok", true).with("ins", 2i32);
        opened.append_child(params);
        let decoded = Tree::decode(&opened.encode()).unwrap();
        assert_eq!(decoded, opened);
        assert_eq!(decoded.child_with_name("params").unwrap().children().len(), 3);
    }

    #[test]
    fn every_var_type_round_trips() {
        let values = [
            Value::Void,
            Value::Undefined,
            Value::Bool(true),
            Value::Bool(false),
            Value::Int(0),
            Value::Int(-1),
            Value::Int(i32::MAX as i64),
            Value::Int64(i32::MAX as i64 + 1),
            Value::Int64(i64::MIN),
            Value::Int64(5), // a small int64 keeps its marker
            Value::Double(-2.25),
            Value::String(String::new()),
            Value::String("héllo\u{1F600}".to_owned()),
            Value::Binary(vec![0, 1, 2, 255]),
            Value::Array(vec![Value::Int(1), Value::String("x".into()), Value::Void]),
        ];
        for (i, value) in values.iter().enumerate() {
            let tree = Tree::new("t").with(format!("p{i}"), value.clone());
            assert_eq!(Tree::decode(&tree.encode()).as_ref(), Some(&tree), "{value:?}");
        }
    }

    #[test]
    fn an_int_is_a_juce_int_while_it_fits() {
        assert_eq!(Tree::new("t").with("v", 5i64).encode(), [b't', 0, 1, 1, b'v', 0, 1, 5, 1, 5, 0, 0, 0, 0]);
        // int64 marker for anything wider
        let big = Tree::new("t").with("v", i64::from(i32::MAX) + 1).encode();
        assert_eq!(&big[6..9], &[1, 9, VAR_INT64]);
    }

    #[test]
    fn an_int64_keeps_its_marker() {
        // JUCE's var keeps int and int64 apart: a small int64 writes marker 6 and reads back as one
        let bytes: &[u8] = &[b't', 0, 1, 1, b'v', 0, 1, 9, VAR_INT64, 5, 0, 0, 0, 0, 0, 0, 0, 0];
        let tree = Tree::decode(bytes).unwrap();
        assert_eq!(tree.get("v"), Some(&Value::Int64(5)));
        assert_eq!(tree.get_int("v"), Some(5));
        assert_eq!(tree.encode(), bytes);
        // From<i64> picks the type by range, as JUCE does
        assert_eq!(Value::from(5i64), Value::Int(5));
        assert_eq!(Value::from(i64::from(i32::MAX) + 1), Value::Int64(i64::from(i32::MAX) + 1));
    }

    #[test]
    fn a_var_payload_is_skipped_to_its_declared_end() {
        // var::readFromStream sets the stream position to the declared end: a marker-only type with
        // extra bytes still leaves the next property readable (JUCE ignores them)
        let bytes: &[u8] = &[
            b't', 0, 1, 2, // type, 2 properties
            b'v', 0, 1, 3, VAR_BOOL_TRUE, 0xaa, 0xbb, // bool with two extra payload bytes
            b'w', 0, 1, 5, VAR_INT, 7, 0, 0, 0, // then a normal int
            0, // no children
        ];
        let tree = Tree::decode(bytes).unwrap();
        assert_eq!(tree.get_bool("v"), Some(true));
        assert_eq!(tree.get_int("w"), Some(7));
        // undefined with an extra byte, likewise
        let undefined: &[u8] = &[b't', 0, 1, 1, b'v', 0, 1, 2, VAR_UNDEFINED, 0xee, 0];
        assert_eq!(Tree::decode(undefined).unwrap().get("v"), Some(&Value::Undefined));
    }

    #[test]
    fn compressed_ints_round_trip_at_every_width() {
        // OutputStream::writeCompressedInt / InputStream::readCompressedInt: a length byte, then the
        // little-endian magnitude, 0x80 in the length byte for a negative value
        for value in [0, 1, 127, 128, 255, 256, 300, -1, -300, i32::MAX, i32::MIN] {
            let mut bytes = Vec::new();
            write_compressed_int(&mut bytes, value);
            let mut reader = Reader { data: &bytes, at: 0 };
            assert_eq!(reader.compressed_int(), Some(value), "{value}");
            assert_eq!(reader.at, bytes.len()); // nothing left over
        }
    }

    #[test]
    fn empty_and_nested_vars_round_trip() {
        let values = [
            Value::Array(vec![]),
            Value::Binary(vec![]),
            Value::Array(vec![Value::Array(vec![Value::Undefined, Value::Bool(false)]), Value::Void]),
        ];
        for (i, value) in values.iter().enumerate() {
            let tree = Tree::new("t").with(format!("p{i}"), value.clone());
            assert_eq!(Tree::decode(&tree.encode()).as_ref(), Some(&tree), "{value:?}");
        }
    }

    #[test]
    fn an_array_payload_ends_where_it_says() {
        // var::readFromStream reads the items, then sets the position to the declared end: extra bytes
        // inside an array's payload are skipped, so the next property still reads
        let mut array = Vec::new();
        write_compressed_int(&mut array, 1); // one item
        write_value(&mut array, &Value::Int(5));
        array.push(0xaa); // not an item: padding inside the payload
        let mut bytes = Vec::new();
        write_str(&mut bytes, "t");
        write_compressed_int(&mut bytes, 2); // two properties
        write_str(&mut bytes, "a");
        write_compressed_int(&mut bytes, (array.len() + 1) as i32);
        bytes.push(VAR_ARRAY);
        bytes.extend_from_slice(&array);
        write_str(&mut bytes, "b");
        write_value(&mut bytes, &Value::Int(7));
        write_compressed_int(&mut bytes, 0); // no children
        let tree = Tree::decode(&bytes).unwrap();
        assert_eq!(tree.get("a"), Some(&Value::Array(vec![Value::Int(5)])));
        assert_eq!(tree.get_int("b"), Some(7));
    }

    #[test]
    fn an_unknown_var_marker_is_refused() {
        // a marker JUCE never writes: this port refuses it rather than guessing a var
        let bytes: &[u8] = &[b't', 0, 1, 1, b'v', 0, 1, 2, 99, 0xff, 0];
        assert_eq!(Tree::decode(bytes), None);
    }

    #[test]
    fn malformed_streams_are_refused() {
        let good = Tree::new("ok").with("seq", 1i32).encode();
        assert_eq!(Tree::decode(&[]), None);
        assert_eq!(Tree::decode(&good[..good.len() - 1]), None); // truncated
        let mut trailing = good.clone();
        trailing.push(0);
        assert_eq!(Tree::decode(&trailing), None); // bytes after the tree
        assert_eq!(Tree::decode(&[0]), None); // no type name
        // a property count past the end
        let lying = [b'x', 0, 0xff, 0xff, 0xff, 0x7f];
        assert_eq!(Tree::decode(&lying), None);
        // a var length past the end
        let short_var = [b'x', 0, 1, b'p', 0, 5, VAR_INT];
        assert_eq!(Tree::decode(&short_var), None);
        // a negative var length
        assert_eq!(Tree::decode(&[b'x', 0, 1, b'p', 0, 0x81, 0x01]), None);
        // a negative property count, even i32::MIN, is refused without panicking
        assert_eq!(Tree::decode(&[b't', 0, 0x84, 0, 0, 0, 0x80]), None);
    }

    #[test]
    fn a_repeated_property_replaces_the_earlier_value_in_place() {
        // JUCE's NamedValueSet holds each name once: a stream naming "a" twice reads as one
        // "a" (the later value) at the first name's place, and re-encodes without the repeat
        let int_var = |v: i32| -> Vec<u8> { vec![1, 5, VAR_INT, v as u8, 0, 0, 0] };
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"t\0");
        bytes.extend_from_slice(&[1, 3]); // compressed 3 properties
        bytes.extend_from_slice(b"a\0");
        bytes.extend_from_slice(&int_var(1));
        bytes.extend_from_slice(b"b\0");
        bytes.extend_from_slice(&int_var(2));
        bytes.extend_from_slice(b"a\0");
        bytes.extend_from_slice(&int_var(3));
        bytes.push(0); // no children
        let tree = Tree::decode(&bytes).unwrap();
        assert_eq!(tree.properties().iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(tree.get_int("a"), Some(3));
        assert_eq!(
            Tree::decode(&tree.encode()).unwrap().properties().iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
    }

    #[test]
    fn the_juce_conversions_answer_for_every_type() {
        // the VariantType handlers (juce_Variant.cpp): toInt / toInt64 / toDouble / toBool / toString
        let cases: [(Value, i32, i64, f64, bool, &str); 13] = [
            (Value::Void, 0, 0, 0.0, false, ""),
            (Value::Undefined, 0, 0, 0.0, false, "undefined"),
            (Value::Bool(true), 1, 1, 1.0, true, "1"),
            (Value::Bool(false), 0, 0, 0.0, false, "0"),
            (Value::Int(-42), -42, -42, -42.0, true, "-42"),
            (Value::Int(0), 0, 0, 0.0, false, "0"),
            (Value::Int64(1 << 40), 0, 1 << 40, 1099511627776.0, true, "1099511627776"),
            (Value::Double(3.9), 3, 3, 3.9, true, "3.9"),
            (Value::Double(-3.9), -3, -3, -3.9, true, "-3.9"),
            (Value::Double(0.0), 0, 0, 0.0, false, "0.0"),
            (Value::String("hello".to_owned()), 0, 0, 0.0, false, "hello"),
            (Value::Binary(vec![1, 2]), 0, 0, 0.0, false, "2.AQI"),
            (Value::Array(vec![]), 0, 0, 0.0, true, "[Array]"),
        ];
        for (value, int, int64, double, boolean, string) in cases {
            assert_eq!(value.to_int(), int, "to_int {value:?}");
            assert_eq!(value.to_int64(), int64, "to_int64 {value:?}");
            assert_eq!(value.to_double(), double, "to_double {value:?}");
            assert_eq!(value.to_bool(), boolean, "to_bool {value:?}");
            assert_eq!(value.to_string(), string, "to_string {value:?}");
        }
        // an int64 truncates into an int; a NaN double is neither 0.0 nor equal to anything
        assert_eq!(Value::Int64(0x1_0000_0001).to_int(), 1);
        assert!(Value::Double(f64::NAN).to_bool());
        assert_eq!(Value::Double(f64::INFINITY).to_string(), "inf");
    }

    #[test]
    fn the_juce_string_number_parses_follow_atoi_and_read_double_value() {
        // String::getIntValue/getLargeIntValue on UTF-8 text are atoi/atoll; getDoubleValue is
        // CharacterFunctions::readDoubleValue with its normalized buffer
        let int = |s: &str| Value::String(s.to_owned()).to_int();
        assert_eq!(int("12345678"), 12345678);
        assert_eq!(int("-1234"), -1234);
        assert_eq!(int("  \t+42x"), 42);
        assert_eq!(int("3.9"), 3);
        assert_eq!(int("0x10"), 0);
        assert_eq!(int("abc"), 0);
        assert_eq!(int(""), 0);
        assert_eq!(int("-"), 0);

        let long = |s: &str| Value::String(s.to_owned()).to_int64();
        assert_eq!(long("12345678"), 12345678);
        assert_eq!(long("-1234"), -1234);
        assert_eq!(long("9223372036854775807"), i64::MAX);
        assert_eq!(long("99999999999999999999999"), i64::MAX);
        assert_eq!(long("-99999999999999999999999"), i64::MIN);

        let double = |s: &str| Value::String(s.to_owned()).to_double();
        assert_eq!(double("12345678"), 12345678.0);
        assert_eq!(double("-1234"), -1234.0);
        assert_eq!(double("1.5e3"), 1500.0);
        assert_eq!(double("  .25"), 0.25);
        assert_eq!(double("0.00123"), 0.00123);
        assert_eq!(double("2.5e-2"), 0.025);
        assert_eq!(double("1e999"), f64::INFINITY);
        assert_eq!(double("-1e999"), f64::NEG_INFINITY);
        assert_eq!(double("1e-999"), 0.0);
        assert_eq!(double("inf"), f64::INFINITY);
        assert_eq!(double("-INF"), f64::NEG_INFINITY);
        assert_eq!(double("infinity"), f64::INFINITY);
        assert!(double("nan").is_nan() && !double("nan").is_sign_negative());
        assert!(double("-nan").is_nan() && !double("-nan").is_sign_negative());
        assert_eq!(double("nonsense"), 0.0);
        assert_eq!(double("ninety"), 0.0);
        assert_eq!(double(""), 0.0);
        assert_eq!(double("-0").to_bits(), (-0.0f64).to_bits());
        // digits past the 18th significant figure fold into the exponent
        assert_eq!(double("123456789012345678901234567890"), "123456789012345678e12".parse::<f64>().unwrap());
        assert_eq!(double("1.23456789012345678901"), "1.23456789012345678".parse::<f64>().unwrap());
    }

    #[test]
    fn the_juce_string_to_bool_reads_numbers_true_and_yes() {
        let boolean = |s: &str| Value::String(s.to_owned()).to_bool();
        assert!(boolean("1"));
        assert!(boolean("2x"));
        assert!(boolean("true"));
        assert!(boolean("  TRUE "));
        assert!(boolean("Yes"));
        assert!(!boolean("0"));
        assert!(!boolean("false"));
        assert!(!boolean(""));
        assert!(!boolean("no"));
    }

    #[test]
    fn the_double_to_string_is_juces_serialise_double() {
        // JUCE's own serialiseDouble expectations (juce_String.cpp's test table)
        let text = |v: f64| Value::Double(v).to_string();
        let cases: [(f64, &str); 20] = [
            (364.0, "364.0"),
            (1e7, "1.0e7"),
            (12345678901.0, "1.2345678901e10"),
            (1234567890123456.7, "1.234567890123457e15"),
            (12345678.901234567, "1.234567890123457e7"),
            (1234567.8901234567, "1.234567890123457e6"),
            (123456.78901234567, "123456.7890123457"),
            (12345.678901234567, "12345.67890123457"),
            (1234.5678901234567, "1234.567890123457"),
            (123.45678901234567, "123.4567890123457"),
            (12.345678901234567, "12.34567890123457"),
            (1.2345678901234567, "1.234567890123457"),
            (0.12345678901234567, "0.1234567890123457"),
            (0.012345678901234567, "0.01234567890123457"),
            (0.0012345678901234567, "0.001234567890123457"),
            (0.00012345678901234567, "0.0001234567890123457"),
            (0.000012345678901234567, "0.00001234567890123457"),
            (0.0000012345678901234567, "1.234567890123457e-6"),
            (0.00000012345678901234567, "1.234567890123457e-7"),
            (4.567, "4.567"),
        ];
        for (value, expected) in cases {
            assert_eq!(text(value), expected, "serialiseDouble({value})");
            assert_eq!(text(-value), format!("-{expected}"), "serialiseDouble({})", -value);
        }
        assert_eq!(text(0.0), "0.0");
        assert_eq!(text(-0.0), "-0.0");
        assert_eq!(text(1.0), "1.0");
    }

    #[test]
    fn the_binary_to_string_is_the_memory_block_base64() {
        // MemoryBlock::toBase64Encoding: "<size>." then unpadded base64, six bits at a time
        assert_eq!(Value::Binary(vec![]).to_string(), "0.");
        assert_eq!(Value::Binary(b"hi".to_vec()).to_string(), "2.aGk");
        assert_eq!(Value::Binary(vec![0xfb, 0xff]).to_string(), "2.+/8");
        assert_eq!(Value::Binary(vec![0x61]).to_string(), "1.YQ");
    }

    #[test]
    fn a_too_deep_tree_is_refused() {
        let mut tree = Tree::new("leaf");
        for _ in 0..(MAX_DEPTH + 2) {
            let mut parent = Tree::new("node");
            parent.append_child(tree);
            tree = parent;
        }
        assert_eq!(Tree::decode(&tree.encode()), None);
    }
}
