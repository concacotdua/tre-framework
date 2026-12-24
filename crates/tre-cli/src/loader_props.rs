use std::collections::BTreeMap;
use std::fmt;

use serde::de::{Error, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{Number, Value};
use tre_ssr::AotRenderContext;

type Row = BTreeMap<String, String>;

// Keep the sorted object tree (including last-wins duplicate keys), but
// deserialize list rows in their final renderer representation. This avoids
// building and then rebuilding a serde_json map for every returned database row.
enum Prop {
    Scalar(String),
    Object(BTreeMap<String, Prop>),
    List(Vec<Row>),
}

impl<'de> Deserialize<'de> for Prop {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(PropVisitor)
    }
}

struct PropVisitor;

impl<'de> Visitor<'de> for PropVisitor {
    type Value = Prop;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON loader value")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Prop, M::Error> {
        let mut fields = BTreeMap::new();
        while let Some((key, value)) = map.next_entry()? {
            fields.insert(key, value);
        }
        Ok(Prop::Object(fields))
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Prop, S::Error> {
        let mut rows = Vec::with_capacity(seq.size_hint().unwrap_or(0));
        while let Some(ListRow(row)) = seq.next_element()? {
            rows.push(row);
        }
        Ok(Prop::List(rows))
    }

    fn visit_str<E: Error>(self, value: &str) -> Result<Prop, E> {
        Ok(Prop::Scalar(value.to_owned()))
    }

    fn visit_string<E: Error>(self, value: String) -> Result<Prop, E> {
        Ok(Prop::Scalar(value))
    }

    fn visit_unit<E: Error>(self) -> Result<Prop, E> {
        Ok(Prop::Scalar(String::new()))
    }

    fn visit_bool<E: Error>(self, value: bool) -> Result<Prop, E> {
        Ok(Prop::Scalar(value.to_string()))
    }

    fn visit_i64<E: Error>(self, value: i64) -> Result<Prop, E> {
        Ok(Prop::Scalar(value.to_string()))
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<Prop, E> {
        Ok(Prop::Scalar(value.to_string()))
    }

    fn visit_f64<E: Error>(self, value: f64) -> Result<Prop, E> {
        Ok(Prop::Scalar(json_float(value)?))
    }
}

struct ListRow(Row);

impl<'de> Deserialize<'de> for ListRow {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(RowVisitor)
    }
}

struct RowVisitor;

impl<'de> Visitor<'de> for RowVisitor {
    type Value = ListRow;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON loader list item")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<ListRow, M::Error> {
        let mut fields = BTreeMap::new();
        while let Some((key, value)) = map.next_entry::<String, Value>()? {
            if let Some(text) = super::scalar_string(value) {
                fields.insert(key, text);
            } else {
                // Nested fields are not renderable as a row's scalar values.
                // A later duplicate still replaces an earlier scalar.
                fields.remove(&key);
            }
        }
        Ok(ListRow(fields))
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<ListRow, S::Error> {
        // Validate the whole item just as serde_json::Value did previously.
        while seq.next_element::<Value>()?.is_some() {}
        Ok(ListRow(BTreeMap::new()))
    }

    fn visit_str<E: Error>(self, value: &str) -> Result<ListRow, E> {
        Ok(scalar_row(value.to_owned()))
    }

    fn visit_string<E: Error>(self, value: String) -> Result<ListRow, E> {
        Ok(scalar_row(value))
    }

    fn visit_unit<E: Error>(self) -> Result<ListRow, E> {
        Ok(scalar_row(String::new()))
    }

    fn visit_bool<E: Error>(self, value: bool) -> Result<ListRow, E> {
        Ok(scalar_row(value.to_string()))
    }

    fn visit_i64<E: Error>(self, value: i64) -> Result<ListRow, E> {
        Ok(scalar_row(value.to_string()))
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<ListRow, E> {
        Ok(scalar_row(value.to_string()))
    }

    fn visit_f64<E: Error>(self, value: f64) -> Result<ListRow, E> {
        Ok(scalar_row(json_float(value)?))
    }
}

fn scalar_row(value: String) -> ListRow {
    ListRow(BTreeMap::from([(String::new(), value)]))
}

fn json_float<E: Error>(value: f64) -> Result<String, E> {
    Number::from_f64(value).map(|number| number.to_string())
        .ok_or_else(|| E::custom("non-finite JSON number"))
}

pub(super) fn decode(raw: &str) -> serde_json::Result<AotRenderContext> {
    let mut ctx = AotRenderContext::default();
    if let Prop::Object(fields) = serde_json::from_str::<Prop>(raw)? {
        populate("props", fields, &mut ctx, 0);
    }
    Ok(ctx)
}

fn populate(prefix: &str, fields: BTreeMap<String, Prop>, ctx: &mut AotRenderContext, depth: usize) {
    if depth > 4 {
        return;
    }
    for (field, value) in fields {
        let key = format!("{prefix}.{field}");
        match value {
            Prop::Object(fields) => populate(&key, fields, ctx, depth + 1),
            Prop::List(rows) => { ctx.lists.insert(key, rows); }
            Prop::Scalar(text) => { ctx.dynamics.insert(key, text); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_loader_rows_match_the_existing_value_path() {
        let fixtures = [
            r#"{"z":"Cây tre 🌿","a":{"b":8},"a.b":9,"rows":[{"z":"old","z":"new","a":true,"nested":{"v":3},"gone":1,"gone":[2],"null":null},{"__proto__":"own","quoted":"a\\b\n\"c","n":-1.25},{"int":18446744073709551615},true,null,"tre",42,1.0,1e-7,[1,2]],"depth":{"b":{"c":{"d":{"e":{"f":{"ignored":1}}}}}},"empty":[]}"#,
            r#"{"rows":[{"multiple":"old","multiple":false}],"rows":[{"replacement":0}]}"#,
            r#"null"#,
            r#"[1,2]"#,
            r#"42.5"#,
        ];
        for raw in fixtures {
            let mut expected = AotRenderContext::default();
            if let Value::Object(fields) = serde_json::from_str::<Value>(raw).unwrap() {
                super::super::populate_props_map("props", fields, &mut expected, 0);
            }
            let actual = decode(raw).unwrap();
            assert_eq!(actual.dynamics, expected.dynamics);
            assert_eq!(actual.lists, expected.lists);
        }
    }

    #[test]
    fn direct_loader_rows_reject_invalid_json_even_inside_ignored_values() {
        for raw in [r#"{"rows":[{"ignored":[1e999]}]}"#, r#"{"rows":[["\ud800"]]}"#, r#"{} trailing"#] {
            assert!(serde_json::from_str::<Value>(raw).is_err());
            assert!(decode(raw).is_err());
        }
    }
}
