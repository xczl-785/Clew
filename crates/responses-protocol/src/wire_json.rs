use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;

/// Decode an event or tool arguments before a map can discard duplicate names.
pub fn parse_wire_json(text: &str) -> Result<Value, serde_json::Error> {
    serde_json::from_str::<WireValue>(text).map(|v| v.0)
}

struct WireValue(Value);

impl<'de> Deserialize<'de> for WireValue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(WireVisitor).map(WireValue)
    }
}

struct WireVisitor;

impl<'de> Visitor<'de> for WireVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value with distinct member names")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
        let mut object = Map::new();
        while let Some(name) = input.next_key::<String>()? {
            if object.contains_key(&name) {
                return Err(de::Error::custom("duplicate JSON member"));
            }
            object.insert(name, input.next_value::<WireValue>()?.0);
        }
        Ok(Value::Object(object))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(value) = input.next_element::<WireValue>()? {
            items.push(value.0);
        }
        Ok(Value::Array(items))
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_f64<E>(self, value: f64) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
}

#[test]
fn rejects_aliases_in_one_object_but_not_siblings() {
    assert!(parse_wire_json(r#"{"args":[{"a":true,"\u0061":true}]}"#).is_err());
    let wire = r#"[{"a":"中�"},{"a":[null,1.25,true,-5,18446744073709551615]}]"#;
    assert_eq!(
        parse_wire_json(wire).unwrap(),
        serde_json::from_str::<Value>(wire).unwrap()
    );
}
