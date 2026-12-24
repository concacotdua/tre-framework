use serde::{Deserialize, Serialize};
use std::fmt;

use crate::error::{TreCode, TreError};

/// Deterministic 64-bit QRL identifier rendered as `c_<16-hex-chars>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct QrlId(String);

impl QrlId {
    /// Derives a deterministic QRL ID from `(module_path, symbol_name)` using FNV-1a 64-bit.
    pub fn from_symbol(module_path: &str, symbol_name: &str) -> Self {
        let mut hash: u64 = 0xcbf29ce484222325;
        for b in module_path
            .as_bytes()
            .iter()
            .chain(std::iter::once(&b':'))
            .chain(symbol_name.as_bytes().iter())
        {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        Self(format!("c_{hash:016x}"))
    }

    /// Validates and wraps an existing QRL ID string.
    pub fn parse(raw: &str) -> Result<Self, TreError> {
        let rest = raw.strip_prefix("c_").ok_or_else(|| {
            TreError::from_code(
                TreCode::Q0001,
                format!("QRL ID `{raw}` must start with `c_`"),
            )
        })?;
        if rest.len() != 16 || !rest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(TreError::from_code(
                TreCode::Q0001,
                format!("QRL ID `{raw}` must contain 16 hex characters after `c_`"),
            ));
        }
        Ok(Self(raw.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for QrlId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Numeric signal index inside a resumable container's snapshot table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SignalId(pub u32);

/// Resumable container identifier emitted on `tre:container="<id>"`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ContainerId(pub String);

impl ContainerId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Complete reference to a lazy-loadable QRL chunk + captured lexical slot indices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QrlRef {
    pub id: QrlId,
    pub chunk: String,
    pub symbol: String,
    #[serde(default)]
    pub capture_slots: Vec<u32>,
}

impl QrlRef {
    pub fn new(
        id: QrlId,
        chunk: impl Into<String>,
        symbol: impl Into<String>,
        capture_slots: Vec<u32>,
    ) -> Self {
        Self {
            id,
            chunk: chunk.into(),
            symbol: symbol.into(),
            capture_slots,
        }
    }

    /// Formats the DOM binding token, e.g. `c_8f2a9c01e4b37d10#0,1` or `c_8f2a9c01e4b37d10`.
    pub fn to_binding_token(&self) -> String {
        if self.capture_slots.is_empty() {
            self.id.as_str().to_string()
        } else {
            let slots: Vec<String> = self.capture_slots.iter().map(ToString::to_string).collect();
            format!("{}#{}", self.id, slots.join(","))
        }
    }

    /// Parses `<event>:<qrl_id>[#slot0,slot1]` from a `tre:on` attribute entry.
    pub fn parse_event_binding(raw: &str) -> Result<(String, QrlId, Vec<u32>), TreError> {
        let (event, target) = raw.split_once(':').ok_or_else(|| {
            TreError::from_code(
                TreCode::Q0001,
                format!("event binding `{raw}` is missing `:` separator"),
            )
        })?;
        if event.is_empty() || !event.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err(TreError::from_code(
                TreCode::Q0001,
                format!("invalid event name `{event}` in `{raw}`"),
            ));
        }

        let (id_part, slots) = match target.split_once('#') {
            Some((id_str, slots_str)) => {
                if slots_str.is_empty() {
                    return Err(TreError::from_code(
                        TreCode::Q0001,
                        format!("trailing `#` with no capture slots in `{raw}`"),
                    ));
                }
                let mut parsed = Vec::new();
                for s in slots_str.split(',') {
                    let slot = s.parse::<u32>().map_err(|_| {
                        TreError::from_code(
                            TreCode::Q0001,
                            format!("invalid capture slot `{s}` in `{raw}`"),
                        )
                    })?;
                    parsed.push(slot);
                }
                (id_str, parsed)
            }
            None => (target, Vec::new()),
        };

        let id = QrlId::parse(id_part)?;
        Ok((event.to_string(), id, slots))
    }
}
