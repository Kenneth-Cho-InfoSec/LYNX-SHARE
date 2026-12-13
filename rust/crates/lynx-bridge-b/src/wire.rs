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
            Value::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Double(v) => Some(*v),
            Value::Int(v) => Some(*v as f64),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(v) => Some(v),
            _ => None,
        }
    }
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
        Value::Int(v)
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
            Some(Value::Int(v))
        }
        VAR_BOOL_TRUE => Some(Value::Bool(true)),
        VAR_BOOL_FALSE => Some(Value::Bool(false)),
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
        VAR_UNDEFINED => Some(Value::Undefined),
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
        tree.properties.push((key, read_value(reader)?));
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
            Value::Int(i32::MAX as i64 + 1),
            Value::Int(i64::MIN),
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
        // a negative property count, even i32::MIN, is refused without panicking
        assert_eq!(Tree::decode(&[b't', 0, 0x84, 0, 0, 0, 0x80]), None);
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
