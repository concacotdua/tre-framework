use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::error::{TreCode, TreError};

const MAGIC: &[u8; 4] = b"TRES";
const VERSION: u8 = 1;
const MAX_DEPTH: usize = 64;

mod tag {
    pub const NULL: u8 = 0x00;
    pub const FALSE: u8 = 0x01;
    pub const TRUE: u8 = 0x02;
    pub const I64: u8 = 0x03;
    pub const F64: u8 = 0x04;
    pub const STRING: u8 = 0x05;
    pub const BYTES: u8 = 0x06;
    pub const DATE: u8 = 0x07;
    pub const BIGINT: u8 = 0x08;
    pub const ARRAY: u8 = 0x09;
    pub const OBJECT: u8 = 0x0A;
    pub const MAP: u8 = 0x0B;
    pub const SET: u8 = 0x0C;
    pub const SIGNAL_REF: u8 = 0x0D;
    pub const QRL_REF: u8 = 0x0E;
}

/// Strongly-typed serializable value inside a Tre Resumable Snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SnapshotValue {
    Null,
    Bool(bool),
    I64(i64),
    F64(f64),
    String(String),
    Bytes(Vec<u8>),
    /// UTC epoch milliseconds.
    Date(i64),
    /// Arbitrary precision integer represented as canonical base-10 string.
    BigInt(String),
    Array(Vec<SnapshotValue>),
    Object(BTreeMap<String, SnapshotValue>),
    Map(Vec<(SnapshotValue, SnapshotValue)>),
    Set(Vec<SnapshotValue>),
    SignalRef(u32),
    QrlRef(String),
}

/// Container-scoped binary state table (`TRES` v1).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub entries: BTreeMap<u32, SnapshotValue>,
}

impl Snapshot {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, slot: u32, value: SnapshotValue) -> Option<SnapshotValue> {
        self.entries.insert(slot, value)
    }

    pub fn get(&self, slot: u32) -> Option<&SnapshotValue> {
        self.entries.get(&slot)
    }

    /// Encodes the snapshot to compact `TRES` v1 binary format.
    pub fn encode(&self) -> Result<Vec<u8>, TreError> {
        let mut buf = Vec::with_capacity(64);
        buf.extend_from_slice(MAGIC);
        buf.push(VERSION);
        let count = u32::try_from(self.entries.len()).map_err(|_| {
            TreError::from_code(TreCode::Q0002, "snapshot entry count exceeds u32::MAX")
        })?;
        buf.extend_from_slice(&count.to_le_bytes());
        for (&slot, value) in &self.entries {
            buf.extend_from_slice(&slot.to_le_bytes());
            encode_value(&mut buf, value, 0)?;
        }
        Ok(buf)
    }

    /// Encodes the snapshot directly to unpadded URL-safe base64 for `<script type="tre/bin">`.
    pub fn encode_base64url(&self) -> Result<String, TreError> {
        Ok(base64url_encode(&self.encode()?))
    }

    /// Decodes a `TRES` v1 binary buffer back into a [`Snapshot`].
    pub fn decode(bytes: &[u8]) -> Result<Self, TreError> {
        let mut cursor = Cursor::new(bytes);
        let magic = cursor.read_exact(4)?;
        if magic != MAGIC {
            return Err(TreError::from_code(
                TreCode::Q0002,
                "invalid snapshot magic header (expected `TRES`)",
            ));
        }
        let version = cursor.read_u8()?;
        if version != VERSION {
            return Err(TreError::from_code(
                TreCode::Q0003,
                format!("unsupported TRES snapshot version `{version}` (expected `{VERSION}`)"),
            ));
        }
        let count = cursor.read_u32()? as usize;
        // Sanity check: each entry takes at least 5 bytes (u32 slot + 1 byte tag).
        if count.saturating_mul(5) > cursor.remaining() {
            return Err(TreError::from_code(
                TreCode::Q0002,
                format!("snapshot declares {count} entries, exceeding remaining {} bytes", cursor.remaining()),
            ));
        }

        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let slot = cursor.read_u32()?;
            let val = decode_value(&mut cursor, 0)?;
            entries.insert(slot, val);
        }
        if cursor.remaining() != 0 {
            return Err(TreError::from_code(
                TreCode::Q0002,
                format!("trailing {} unexpected bytes in snapshot", cursor.remaining()),
            ));
        }
        Ok(Self { entries })
    }

    /// Decodes a URL-safe base64 string into a [`Snapshot`].
    pub fn decode_base64url(encoded: &str) -> Result<Self, TreError> {
        let raw = base64url_decode(encoded)?;
        Self::decode(&raw)
    }
}

fn encode_value(buf: &mut Vec<u8>, value: &SnapshotValue, depth: usize) -> Result<(), TreError> {
    if depth >= MAX_DEPTH {
        return Err(TreError::from_code(
            TreCode::Q0003,
            format!("snapshot nesting depth exceeds limit of {MAX_DEPTH}"),
        ));
    }
    match value {
        SnapshotValue::Null => buf.push(tag::NULL),
        SnapshotValue::Bool(false) => buf.push(tag::FALSE),
        SnapshotValue::Bool(true) => buf.push(tag::TRUE),
        SnapshotValue::I64(n) => {
            buf.push(tag::I64);
            buf.extend_from_slice(&n.to_le_bytes());
        }
        SnapshotValue::F64(n) => {
            buf.push(tag::F64);
            buf.extend_from_slice(&n.to_le_bytes());
        }
        SnapshotValue::String(s) => {
            buf.push(tag::STRING);
            write_len_bytes(buf, s.as_bytes())?;
        }
        SnapshotValue::Bytes(b) => {
            buf.push(tag::BYTES);
            write_len_bytes(buf, b)?;
        }
        SnapshotValue::Date(ms) => {
            buf.push(tag::DATE);
            buf.extend_from_slice(&ms.to_le_bytes());
        }
        SnapshotValue::BigInt(s) => {
            if !is_valid_bigint_decimal(s) {
                return Err(TreError::from_code(
                    TreCode::Q0002,
                    format!("invalid BigInt representation `{s}`"),
                ));
            }
            buf.push(tag::BIGINT);
            write_len_bytes(buf, s.as_bytes())?;
        }
        SnapshotValue::Array(items) => {
            buf.push(tag::ARRAY);
            write_u32_len(buf, items.len())?;
            for item in items {
                encode_value(buf, item, depth + 1)?;
            }
        }
        SnapshotValue::Object(map) => {
            buf.push(tag::OBJECT);
            write_u32_len(buf, map.len())?;
            for (k, v) in map {
                write_len_bytes(buf, k.as_bytes())?;
                encode_value(buf, v, depth + 1)?;
            }
        }
        SnapshotValue::Map(pairs) => {
            buf.push(tag::MAP);
            write_u32_len(buf, pairs.len())?;
            for (k, v) in pairs {
                encode_value(buf, k, depth + 1)?;
                encode_value(buf, v, depth + 1)?;
            }
        }
        SnapshotValue::Set(items) => {
            buf.push(tag::SET);
            write_u32_len(buf, items.len())?;
            for item in items {
                encode_value(buf, item, depth + 1)?;
            }
        }
        SnapshotValue::SignalRef(id) => {
            buf.push(tag::SIGNAL_REF);
            buf.extend_from_slice(&id.to_le_bytes());
        }
        SnapshotValue::QrlRef(qrl) => {
            buf.push(tag::QRL_REF);
            write_len_bytes(buf, qrl.as_bytes())?;
        }
    }
    Ok(())
}

fn decode_value(cursor: &mut Cursor<'_>, depth: usize) -> Result<SnapshotValue, TreError> {
    if depth >= MAX_DEPTH {
        return Err(TreError::from_code(
            TreCode::Q0003,
            format!("snapshot nesting depth exceeds limit of {MAX_DEPTH}"),
        ));
    }
    let t = cursor.read_u8()?;
    match t {
        tag::NULL => Ok(SnapshotValue::Null),
        tag::FALSE => Ok(SnapshotValue::Bool(false)),
        tag::TRUE => Ok(SnapshotValue::Bool(true)),
        tag::I64 => Ok(SnapshotValue::I64(cursor.read_i64()?)),
        tag::F64 => Ok(SnapshotValue::F64(cursor.read_f64()?)),
        tag::STRING => Ok(SnapshotValue::String(cursor.read_string()?)),
        tag::BYTES => Ok(SnapshotValue::Bytes(cursor.read_len_bytes()?.to_vec())),
        tag::DATE => Ok(SnapshotValue::Date(cursor.read_i64()?)),
        tag::BIGINT => {
            let s = cursor.read_string()?;
            if !is_valid_bigint_decimal(&s) {
                return Err(TreError::from_code(
                    TreCode::Q0002,
                    format!("invalid BigInt string `{s}` in snapshot"),
                ));
            }
            Ok(SnapshotValue::BigInt(s))
        }
        tag::ARRAY => {
            let len = cursor.read_u32()? as usize;
            if len > cursor.remaining() {
                return Err(TreError::from_code(TreCode::Q0002, "truncated array in snapshot"));
            }
            let mut out = Vec::with_capacity(len);
            for _ in 0..len {
                out.push(decode_value(cursor, depth + 1)?);
            }
            Ok(SnapshotValue::Array(out))
        }
        tag::OBJECT => {
            let len = cursor.read_u32()? as usize;
            if len.saturating_mul(5) > cursor.remaining() {
                return Err(TreError::from_code(TreCode::Q0002, "truncated object in snapshot"));
            }
            let mut map = BTreeMap::new();
            for _ in 0..len {
                let k = cursor.read_string()?;
                let v = decode_value(cursor, depth + 1)?;
                map.insert(k, v);
            }
            Ok(SnapshotValue::Object(map))
        }
        tag::MAP => {
            let len = cursor.read_u32()? as usize;
            if len.saturating_mul(2) > cursor.remaining() {
                return Err(TreError::from_code(TreCode::Q0002, "truncated map in snapshot"));
            }
            let mut pairs = Vec::with_capacity(len);
            for _ in 0..len {
                let k = decode_value(cursor, depth + 1)?;
                let v = decode_value(cursor, depth + 1)?;
                pairs.push((k, v));
            }
            Ok(SnapshotValue::Map(pairs))
        }
        tag::SET => {
            let len = cursor.read_u32()? as usize;
            if len > cursor.remaining() {
                return Err(TreError::from_code(TreCode::Q0002, "truncated set in snapshot"));
            }
            let mut items = Vec::with_capacity(len);
            for _ in 0..len {
                items.push(decode_value(cursor, depth + 1)?);
            }
            Ok(SnapshotValue::Set(items))
        }
        tag::SIGNAL_REF => Ok(SnapshotValue::SignalRef(cursor.read_u32()?)),
        tag::QRL_REF => Ok(SnapshotValue::QrlRef(cursor.read_string()?)),
        other => Err(TreError::from_code(
            TreCode::Q0003,
            format!("unknown snapshot type tag `0x{other:02x}`"),
        )),
    }
}

fn is_valid_bigint_decimal(s: &str) -> bool {
    let digits = s.strip_prefix('-').unwrap_or(s);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

fn write_u32_len(buf: &mut Vec<u8>, len: usize) -> Result<(), TreError> {
    let n = u32::try_from(len)
        .map_err(|_| TreError::from_code(TreCode::Q0002, "collection length exceeds u32::MAX"))?;
    buf.extend_from_slice(&n.to_le_bytes());
    Ok(())
}

fn write_len_bytes(buf: &mut Vec<u8>, bytes: &[u8]) -> Result<(), TreError> {
    write_u32_len(buf, bytes.len())?;
    buf.extend_from_slice(bytes);
    Ok(())
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    fn read_exact(&mut self, n: usize) -> Result<&'a [u8], TreError> {
        let end = self.pos.checked_add(n).ok_or_else(|| {
            TreError::from_code(TreCode::Q0002, "snapshot cursor overflow")
        })?;
        if end > self.bytes.len() {
            return Err(TreError::from_code(
                TreCode::Q0002,
                "unexpected end of TRES snapshot buffer",
            ));
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, TreError> {
        Ok(self.read_exact(1)?[0])
    }

    fn read_u32(&mut self) -> Result<u32, TreError> {
        let arr: [u8; 4] = self.read_exact(4)?.try_into().expect("4 bytes");
        Ok(u32::from_le_bytes(arr))
    }

    fn read_i64(&mut self) -> Result<i64, TreError> {
        let arr: [u8; 8] = self.read_exact(8)?.try_into().expect("8 bytes");
        Ok(i64::from_le_bytes(arr))
    }

    fn read_f64(&mut self) -> Result<f64, TreError> {
        let arr: [u8; 8] = self.read_exact(8)?.try_into().expect("8 bytes");
        Ok(f64::from_le_bytes(arr))
    }

    fn read_len_bytes(&mut self) -> Result<&'a [u8], TreError> {
        let len = self.read_u32()? as usize;
        self.read_exact(len)
    }

    fn read_string(&mut self) -> Result<String, TreError> {
        let raw = self.read_len_bytes()?;
        std::str::from_utf8(raw)
            .map(str::to_string)
            .map_err(|_| TreError::from_code(TreCode::Q0002, "invalid UTF-8 string in snapshot"))
    }
}

const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Encodes arbitrary bytes into unpadded URL-safe base64 (`RFC 4648 §5`).
pub fn base64url_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let chunks = input.chunks_exact(3);
    let rem = chunks.remainder();
    for c in chunks {
        let n = ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | (c[2] as u32);
        out.push(B64URL[((n >> 18) & 0x3F) as usize] as char);
        out.push(B64URL[((n >> 12) & 0x3F) as usize] as char);
        out.push(B64URL[((n >> 6) & 0x3F) as usize] as char);
        out.push(B64URL[(n & 0x3F) as usize] as char);
    }
    match rem.len() {
        1 => {
            let n = (rem[0] as u32) << 16;
            out.push(B64URL[((n >> 18) & 0x3F) as usize] as char);
            out.push(B64URL[((n >> 12) & 0x3F) as usize] as char);
        }
        2 => {
            let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
            out.push(B64URL[((n >> 18) & 0x3F) as usize] as char);
            out.push(B64URL[((n >> 12) & 0x3F) as usize] as char);
            out.push(B64URL[((n >> 6) & 0x3F) as usize] as char);
        }
        _ => {}
    }
    out
}

/// Decodes unpadded URL-safe base64 (`RFC 4648 §5`).
pub fn base64url_decode(input: &str) -> Result<Vec<u8>, TreError> {
    let bytes = input.as_bytes();
    if bytes.len() % 4 == 1 {
        return Err(TreError::from_code(
            TreCode::Q0002,
            "invalid base64url snapshot length",
        ));
    }
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for &b in bytes {
        let val = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'-' => 62,
            b'_' => 63,
            _ => {
                return Err(TreError::from_code(
                    TreCode::Q0002,
                    format!("invalid base64url byte `0x{b:02x}` in snapshot"),
                ));
            }
        };
        acc = (acc << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}
