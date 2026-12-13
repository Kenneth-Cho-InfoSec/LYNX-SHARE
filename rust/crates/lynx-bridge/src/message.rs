//! The sandbox's messages: a `ValueTree`-like tree (a type name, named properties, child trees) and its
//! binary form, byte-compatible with JUCE's `ValueTree::writeToStream` / `readFromStream`.
//!
//! The C++ sends `juce::ValueTree`s over JUCE's child-process pipe (`engine/SandboxWorker.cpp`,
//! `engine/PluginSandbox.cpp`): `open`, `close`, `getState`, `setState`, `showEditor`, `hideEditor`, `hang`,
//! `crash`, `key`, and the replies (`opened`, `state`, `ok`) carrying their request's `seq` and `slot`.
//! [`Message`] is that tree. The stream is JUCE's: a NUL-terminated type name, a compressed property
//! count, each property (NUL-terminated name + `var` marker and payload), a compressed child count and the
//! children recursively. A Rust bridge can therefore talk to a C++ LYNX and back.
//!
//! Property order: JUCE keeps insertion order; this tree is sorted by name. JUCE reads properties by
//! name, so the streams interoperate, they are just not byte-identical for trees built in another order.

use std::collections::BTreeMap;

/// A property value (`juce::var`): the four types the sandbox's messages use.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Double(f64),
    String(String),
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

impl From<f32> for Value {
    fn from(v: f32) -> Self {
        Value::Double(v as f64)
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

/// One message: its type name, its properties and its child trees (JUCE's `ValueTree`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub kind: String,
    properties: BTreeMap<String, Value>,
    children: Vec<Message>,
}

impl Message {
    pub fn new(kind: impl Into<String>) -> Self {
        Self { kind: kind.into(), properties: BTreeMap::new(), children: Vec::new() }
    }

    pub fn with(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.set(key, value);
        self
    }

    pub fn set(&mut self, key: impl Into<String>, value: impl Into<Value>) {
        self.properties.insert(key.into(), value.into());
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.properties.get(key)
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

    pub fn children(&self) -> &[Message] {
        &self.children
    }

    pub fn append_child(&mut self, child: Message) {
        self.children.push(child);
    }

    pub fn with_child(mut self, child: Message) -> Self {
        self.append_child(child);
        self
    }

    /// The first child with that type name (JUCE's `getChildWithName`).
    pub fn child_with_name(&self, kind: &str) -> Option<&Message> {
        self.children.iter().find(|c| c.kind == kind)
    }

    pub fn property_count(&self) -> usize {
        self.properties.len()
    }

    /// The binary form: JUCE's `ValueTree` stream (see the module docs).
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_message(&mut out, self);
        out
    }

    /// Reads a message written by [`Message::encode`] (or by JUCE); `None` when the data is truncated or
    /// corrupted, or carries bytes after the tree.
    pub fn decode(data: &[u8]) -> Option<Message> {
        let mut reader = Reader { data, at: 0 };
        let message = read_message(&mut reader, 0)?;
        (reader.at == data.len()).then_some(message)
    }
}

/// JUCE's `ValueTreeStreamLimits::maxNestingDepth`.
const MAX_DEPTH: usize = 256;

// var stream markers (juce_Variant.cpp)
const VAR_INT: u8 = 1;
const VAR_BOOL_TRUE: u8 = 2;
const VAR_BOOL_FALSE: u8 = 3;
const VAR_DOUBLE: u8 = 4;
const VAR_STRING: u8 = 5;
const VAR_INT64: u8 = 6;

/// `OutputStream::writeString`: UTF-8 bytes and a NUL.
fn write_str(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(text.as_bytes());
    out.push(0);
}

/// `OutputStream::writeCompressedInt`: one length byte (with 0x80 for a negative value) then the
/// little-endian magnitude bytes.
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

/// `var::writeToStream` for the types the sandbox uses.
fn write_value(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Bool(true) => {
            write_compressed_int(out, 1);
            out.push(VAR_BOOL_TRUE);
        }
        Value::Bool(false) => {
            write_compressed_int(out, 1);
            out.push(VAR_BOOL_FALSE);
        }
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
            let len = s.len() + 1; // the NUL
            write_compressed_int(out, (len + 1) as i32);
            out.push(VAR_STRING);
            write_str(out, s);
        }
    }
}

fn write_message(out: &mut Vec<u8>, message: &Message) {
    write_str(out, &message.kind);
    write_compressed_int(out, message.properties.len() as i32);
    for (key, value) in &message.properties {
        write_str(out, key);
        write_value(out, value);
    }
    write_compressed_int(out, message.children.len() as i32);
    for child in &message.children {
        write_message(out, child);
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
        Some(if size & 0x80 != 0 { -value } else { value })
    }
}

/// `var::readFromStream` for the types the sandbox uses; `None` for a void / undefined / array / binary
/// value (a sandbox property is never one).
fn read_value(reader: &mut Reader<'_>) -> Option<Value> {
    let num_bytes = reader.compressed_int()?;
    if num_bytes <= 0 {
        return None;
    }
    match reader.u8()? {
        VAR_INT => Some(Value::Int(reader.i32()? as i64)),
        VAR_INT64 => Some(Value::Int(reader.i64()?)),
        VAR_BOOL_TRUE => Some(Value::Bool(true)),
        VAR_BOOL_FALSE => Some(Value::Bool(false)),
        VAR_DOUBLE => Some(Value::Double(reader.f64()?)),
        VAR_STRING => {
            let bytes = reader.take((num_bytes - 1) as usize)?;
            let len = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
            Some(Value::String(String::from_utf8(bytes[..len].to_vec()).ok()?))
        }
        _ => {
            reader.take((num_bytes - 1) as usize)?; // skip what we do not represent
            None
        }
    }
}

fn read_message(reader: &mut Reader<'_>, depth: usize) -> Option<Message> {
    if depth >= MAX_DEPTH {
        return None;
    }
    let kind = reader.string()?;
    if kind.is_empty() {
        return None; // JUCE: an empty type is a null tree
    }
    let mut message = Message::new(kind);
    let property_count = reader.compressed_int()?;
    for _ in 0..property_count.max(0) {
        let key = reader.string()?;
        if key.is_empty() {
            return Some(message); // JUCE stops at a corrupt property name
        }
        let value = read_value(reader)?;
        message.properties.insert(key, value);
    }
    let child_count = reader.compressed_int()?;
    for _ in 0..child_count.max(0) {
        message.children.push(read_message(reader, depth + 1)?);
    }
    Some(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_value_type_round_trips() {
        let message = Message::new("open")
            .with("seq", 7)
            .with("slot", 3)
            .with("ok", true)
            .with("sampleRate", 48000.0)
            .with("shm", "LYNX-sandbox-1-2")
            .with("state", "");
        assert_eq!(Message::decode(&message.encode()), Some(message));
    }

    #[test]
    fn nested_children_round_trip() {
        let mut params = Message::new("params");
        for i in 0..3 {
            params.append_child(
                Message::new("p")
                    .with("name", format!("p{i}"))
                    .with("default", 0.5f64)
                    .with("value", i as f64)
                    .with("discrete", i == 1),
            );
        }
        let mut opened = Message::new("opened").with("ok", true).with("ins", 2);
        opened.append_child(params);
        let decoded = Message::decode(&opened.encode()).unwrap();
        assert_eq!(decoded, opened);
        let child = decoded.child_with_name("params").unwrap();
        assert_eq!(child.children().len(), 3);
        assert_eq!(child.children()[1].get_str("name"), Some("p1"));
        assert_eq!(child.children()[1].get_bool("discrete"), Some(true));
    }

    #[test]
    fn getters_keep_the_cpp_conversions() {
        let m = Message::new("x").with("i", 5).with("d", 2.5).with("b", false).with("s", "hi");
        assert_eq!(m.get_int("i"), Some(5));
        assert_eq!(m.get_f64("i"), Some(5.0)); // (an int var reads as a double)
        assert_eq!(m.get_f64("d"), Some(2.5));
        assert_eq!(m.get_bool("b"), Some(false));
        assert_eq!(m.get_str("s"), Some("hi"));
        assert_eq!(m.get_int("d"), None);
        assert_eq!(m.get_str("missing"), None);
    }

    #[test]
    fn malformed_data_is_refused() {
        let good = Message::new("ok").with("seq", 1).encode();
        assert_eq!(Message::decode(&[]), None);
        assert_eq!(Message::decode(b"XXXX"), None); // no NUL-terminated type
        assert_eq!(Message::decode(&good[..good.len() - 1]), None); // truncated
        let mut trailing = good.clone();
        trailing.push(0);
        assert_eq!(Message::decode(&trailing), None); // bytes after the tree
        // a property count past the end
        let mut lying = b"x\0".to_vec();
        lying.extend_from_slice(&[4, 0xff, 0xff, 0xff, 0x7f]); // compressedInt (i32::MAX)
        assert_eq!(Message::decode(&lying), None);
    }

    #[test]
    fn the_stream_is_juce_byte_compatible() {
        // ValueTree::writeToStream: "a\0", 1 property, "b\0" + var(true), 1 child, "c\0", 0, 0
        let mut child = Message::new("c");
        let mut parent = Message::new("a").with("b", true);
        parent.append_child(child.clone());
        assert_eq!(parent.encode(), vec![b'a', 0, 1, 1, b'b', 0, 1, 1, 2, 1, 1, b'c', 0, 0, 0]);
        assert_eq!(Message::decode(&parent.encode()), Some(parent));
        // a negative compressed int: -1 is 0x81 then 0x01
        child.set("n", -1);
        let bytes = child.encode();
        assert_eq!(bytes, vec![b'c', 0, 1, 1, b'n', 0, 1, 5, 1, 0xff, 0xff, 0xff, 0xff, 0]);
        // an int that does not fit in 32 bits is JUCE's int64 marker (6), a small one the int marker (1)
        let marker = |message: &Message| {
            let bytes = message.encode();
            let at = bytes.windows(2).position(|w| w == b"v\0").unwrap();
            (bytes[at + 3], bytes[at + 4])
        };
        assert_eq!(marker(&Message::new("x").with("v", 1)), (5, VAR_INT));
        assert_eq!(marker(&Message::new("x").with("v", i32::MAX as i64 + 1)), (9, VAR_INT64));
    }

    #[test]
    fn a_too_deep_tree_is_refused() {
        let mut message = Message::new("leaf");
        for _ in 0..(MAX_DEPTH + 2) {
            let mut parent = Message::new("node");
            parent.append_child(message);
            message = parent;
        }
        assert_eq!(Message::decode(&message.encode()), None);
    }
}
