use std::collections::BTreeMap;
use std::fmt::Write;
use std::io;

use serde::ser::{Error, SerializeMap, SerializeSeq};
use serde::{Serialize, Serializer};
use tre_router::postgres::types::{FromSql, Type};
use tre_router::postgres::{Column, Row};

/// Text-only PostgreSQL results can become renderer rows directly: the JS
/// JSON round-trip would preserve the exact strings, map null to an empty
/// display value and keep the last duplicate column. For every other type or
/// conversion failure, the caller resumes the original JSON continuation
/// with the same query result.
pub(super) fn text_render_rows(rows: &[Row]) -> Option<Vec<BTreeMap<String, String>>> {
    if rows.first().is_some_and(|row| row.columns().iter().any(|column| column.ty() != Type::TEXT)) {
        return None;
    }
    rows.iter().map(|row| {
        row.columns().iter().enumerate().map(|(index, column)| {
            let value: Option<&str> = row.get(index).ok()?;
            Some((column.name().to_owned(), value.unwrap_or_default().to_owned()))
        }).collect::<Option<BTreeMap<_, _>>>()
    }).collect()
}

pub(super) fn encode_rows(rows: &[Row], first_only: bool) -> serde_json::Result<Vec<u8>> {
    let Some(first) = rows.first() else {
        return Ok(if first_only { b"null".to_vec() } else { b"[]".to_vec() });
    };
    let mut columns: Vec<_> = first.columns().iter().enumerate().collect();
    // Match the key order of the JSON map used by the JS bridge. For duplicate
    // names, JSON parsing retains the value of the last column.
    columns.sort_by(|(_, a), (_, b)| a.name().cmp(b.name()));
    if first_only {
        let result = serde_json::to_vec(&JsonRow(first, &columns))?;
        for row in &rows[1..] {
            serde_json::to_writer(io::sink(), &JsonRow(row, &columns))?;
        }
        Ok(result)
    } else {
        serde_json::to_vec(&JsonRows(rows, &columns))
    }
}

type Columns<'a> = [(usize, &'a Column)];

struct JsonRows<'a>(&'a [Row], &'a Columns<'a>);
struct JsonRow<'a>(&'a Row, &'a Columns<'a>);

impl Serialize for JsonRows<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut array = serializer.serialize_seq(Some(self.0.len()))?;
        for row in self.0 {
            array.serialize_element(&JsonRow(row, self.1))?;
        }
        array.end()
    }
}

impl Serialize for JsonRow<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.1.len()))?;
        for &(index, column) in self.1 {
            let name = column.name();
            match column.ty() {
                Type::BOOL => map.serialize_entry(name, &nullable::<bool, S::Error>(self.0, index)?)?,
                Type::INT2 | Type::INT4 | Type::INT8 => {
                    map.serialize_entry(name, &nullable::<i64, S::Error>(self.0, index)?)?;
                }
                Type::FLOAT4 | Type::FLOAT8 => {
                    map.serialize_entry(name, &nullable::<f64, S::Error>(self.0, index)?)?;
                }
                Type::JSON | Type::JSONB => {
                    let json = nullable::<&str, S::Error>(self.0, index)?;
                    match json.and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok()) {
                        Some(value) => map.serialize_entry(name, &value)?,
                        None => map.serialize_entry(name, &json)?,
                    }
                }
                Type::BYTEA => {
                    let bytes = nullable::<&[u8], S::Error>(self.0, index)?;
                    map.serialize_entry(name, &bytes.map(hex_bytes))?;
                }
                _ => map.serialize_entry(name, &nullable::<&str, S::Error>(self.0, index)?)?,
            }
        }
        map.end()
    }
}

fn nullable<'a, T: FromSql<'a>, E: Error>(row: &'a Row, index: usize) -> Result<Option<T>, E> {
    row.get(index).map_err(E::custom)
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(2 + bytes.len() * 2);
    out.push_str("\\x");
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}
