//! JSON's string domain is UTF-16, which includes isolated surrogate code units.
//! Keep that domain explicit instead of routing it through Rust's UTF-8 String.
use serde::Serialize;
use std::fmt;
use std::ops::{Index, IndexMut};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JsString {
    units: Vec<u16>,
    utf8: Option<String>,
}
impl JsString {
    pub fn from_units(units: Vec<u16>) -> Self {
        let utf8 = String::from_utf16(&units).ok();
        Self { units, utf8 }
    }
    pub fn units(&self) -> &[u16] {
        &self.units
    }
    pub fn as_str(&self) -> Option<&str> {
        self.utf8.as_deref()
    }
    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
    }
    pub fn len(&self) -> usize {
        self.units.len()
    }
    pub fn is_blank(&self) -> bool {
        self.units.iter().all(|u| matches!(*u, 0x0009..=0x000d | 0x0020 | 0x00a0 | 0x1680 | 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff))
    }
    pub fn sanitized(&self) -> Self {
        let mut units = Vec::new();
        let mut i = 0;
        while i < self.units.len() {
            let u = self.units[i];
            if (0xd800..=0xdbff).contains(&u) {
                if self
                    .units
                    .get(i + 1)
                    .is_some_and(|v| (0xdc00..=0xdfff).contains(v))
                {
                    units.push(u);
                    units.push(self.units[i + 1]);
                    i += 2;
                    continue;
                }
            } else if !(0xdc00..=0xdfff).contains(&u) {
                units.push(u);
            }
            i += 1;
        }
        Self::from_units(units)
    }
    pub fn to_lowercase(&self) -> String {
        self.as_str()
            .expect("metadata key must be scalar Unicode")
            .to_lowercase()
    }
    pub fn eq_ignore_ascii_case(&self, other: &str) -> bool {
        self.as_str().is_some_and(|s| s.eq_ignore_ascii_case(other))
    }
}
impl From<&str> for JsString {
    fn from(s: &str) -> Self {
        Self {
            units: s.encode_utf16().collect(),
            utf8: Some(s.into()),
        }
    }
}
impl From<String> for JsString {
    fn from(s: String) -> Self {
        Self::from(s.as_str())
    }
}
impl From<&String> for JsString {
    fn from(s: &String) -> Self {
        Self::from(s.as_str())
    }
}
impl From<&JsString> for JsString {
    fn from(s: &JsString) -> Self {
        s.clone()
    }
}
impl PartialEq<str> for JsString {
    fn eq(&self, s: &str) -> bool {
        self.units.iter().copied().eq(s.encode_utf16())
    }
}
impl PartialEq<&str> for JsString {
    fn eq(&self, s: &&str) -> bool {
        self == *s
    }
}
impl PartialEq<String> for JsString {
    fn eq(&self, s: &String) -> bool {
        self == s.as_str()
    }
}
impl fmt::Display for JsString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.as_str() {
            Some(s) => f.write_str(s),
            None => write!(f, "{}", quote(self)),
        }
    }
}
impl Serialize for JsString {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serde_json::value::RawValue::from_string(quote(self))
            .map_err(serde::ser::Error::custom)?
            .serialize(serializer)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    entries: Vec<(JsString, JsValue)>,
}
impl Map {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn insert(&mut self, key: impl Into<JsString>, value: JsValue) -> Option<JsValue> {
        let key = key.into();
        if let Some((_, v)) = self.entries.iter_mut().find(|(k, _)| k == &key) {
            return Some(std::mem::replace(v, value));
        }
        self.entries.push((key, value));
        None
    }
    pub fn get(&self, key: impl Into<JsString>) -> Option<&JsValue> {
        let key = key.into();
        self.entries.iter().find(|(k, _)| k == &key).map(|(_, v)| v)
    }
    pub fn get_mut(&mut self, key: impl Into<JsString>) -> Option<&mut JsValue> {
        let key = key.into();
        self.entries
            .iter_mut()
            .find(|(k, _)| k == &key)
            .map(|(_, v)| v)
    }
    pub fn remove(&mut self, key: impl Into<JsString>) -> Option<JsValue> {
        let key = key.into();
        self.entries
            .iter()
            .position(|(k, _)| k == &key)
            .map(|i| self.entries.remove(i).1)
    }
    pub fn shift_remove(&mut self, key: impl Into<JsString>) -> Option<JsValue> {
        self.remove(key)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&JsString, &JsValue)> {
        self.entries.iter().map(|(k, v)| (k, v))
    }
    pub fn keys(&self) -> impl Iterator<Item = &JsString> {
        self.entries.iter().map(|(k, _)| k)
    }
}
impl<'a> IntoIterator for &'a Map {
    type Item = (&'a JsString, &'a JsValue);
    type IntoIter = std::iter::Map<
        std::slice::Iter<'a, (JsString, JsValue)>,
        fn(&(JsString, JsValue)) -> (&JsString, &JsValue),
    >;
    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter().map(|(k, v)| (k, v))
    }
}
impl Serialize for Map {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        JsValue::Object(self.clone()).serialize(s)
    }
}

#[derive(Clone, Debug)]
pub enum JsValue {
    Null,
    Bool(bool),
    Number(f64),
    String(JsString),
    Array(Vec<JsValue>),
    Object(Map),
}
pub type Value = JsValue;
impl From<&str> for JsValue {
    fn from(value: &str) -> Self {
        Self::String(value.into())
    }
}
impl From<String> for JsValue {
    fn from(value: String) -> Self {
        Self::String(value.into())
    }
}
impl From<JsString> for JsValue {
    fn from(value: JsString) -> Self {
        Self::String(value)
    }
}
impl JsValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => s.as_str(),
            _ => None,
        }
    }
    pub fn as_js_string(&self) -> Option<&JsString> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_u64(&self) -> Option<u64> {
        self.as_f64()
            .filter(|v| v.is_finite() && *v >= 0.0 && v.fract() == 0.0)
            .map(|v| v as u64)
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&Vec<Self>> {
        match self {
            Self::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Self>> {
        match self {
            Self::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_object(&self) -> Option<&Map> {
        match self {
            Self::Object(o) => Some(o),
            _ => None,
        }
    }
    pub fn as_object_mut(&mut self) -> Option<&mut Map> {
        match self {
            Self::Object(o) => Some(o),
            _ => None,
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }
    pub fn is_string(&self) -> bool {
        matches!(self, Self::String(_))
    }
    pub fn is_object(&self) -> bool {
        matches!(self, Self::Object(_))
    }
    pub fn is_array(&self) -> bool {
        matches!(self, Self::Array(_))
    }
    pub fn get(&self, key: impl Into<JsString>) -> Option<&Self> {
        self.as_object().and_then(|o| o.get(key))
    }
    pub fn get_mut(&mut self, key: impl Into<JsString>) -> Option<&mut Self> {
        self.as_object_mut().and_then(|o| o.get_mut(key))
    }
}
static NULL: JsValue = JsValue::Null;
impl Index<&str> for JsValue {
    type Output = Self;
    fn index(&self, k: &str) -> &Self {
        self.get(k).unwrap_or(&NULL)
    }
}
impl Index<&String> for JsValue {
    type Output = Self;
    fn index(&self, k: &String) -> &Self {
        &self[k.as_str()]
    }
}
impl Index<&JsString> for JsValue {
    type Output = Self;
    fn index(&self, k: &JsString) -> &Self {
        self.get(k).unwrap_or(&NULL)
    }
}
impl Index<usize> for JsValue {
    type Output = Self;
    fn index(&self, k: usize) -> &Self {
        self.as_array().and_then(|a| a.get(k)).unwrap_or(&NULL)
    }
}
impl IndexMut<&str> for JsValue {
    fn index_mut(&mut self, k: &str) -> &mut Self {
        self.index_mut(&JsString::from(k))
    }
}
impl IndexMut<&String> for JsValue {
    fn index_mut(&mut self, k: &String) -> &mut Self {
        self.index_mut(k.as_str())
    }
}
impl IndexMut<&JsString> for JsValue {
    fn index_mut(&mut self, k: &JsString) -> &mut Self {
        if self.is_null() {
            *self = Self::Object(Map::new());
        }
        let map = self.as_object_mut().expect("JSON object required");
        if map.get(k).is_none() {
            map.insert(k, Self::Null);
        }
        map.get_mut(k).unwrap()
    }
}
impl IndexMut<usize> for JsValue {
    fn index_mut(&mut self, k: usize) -> &mut Self {
        &mut self.as_array_mut().expect("JSON array required")[k]
    }
}
impl PartialEq for JsValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Null, Self::Null) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Number(a), Self::Number(b)) => a == b || (a.is_nan() && b.is_nan()),
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Array(a), Self::Array(b)) => a == b,
            (Self::Object(a), Self::Object(b)) => {
                a.len() == b.len() && a.iter().all(|(k, v)| b.get(k) == Some(v))
            }
            _ => false,
        }
    }
}
impl PartialEq<&str> for JsValue {
    fn eq(&self, s: &&str) -> bool {
        matches!(self,Self::String(t)if t==*s)
    }
}
impl PartialEq<str> for JsValue {
    fn eq(&self, s: &str) -> bool {
        matches!(self, Self::String(t) if t == s)
    }
}
impl PartialEq<bool> for JsValue {
    fn eq(&self, b: &bool) -> bool {
        self.as_bool() == Some(*b)
    }
}
impl PartialEq<i32> for JsValue {
    fn eq(&self, n: &i32) -> bool {
        self.as_f64() == Some(*n as f64)
    }
}
impl PartialEq<serde_json::Value> for JsValue {
    fn eq(&self, v: &serde_json::Value) -> bool {
        to_serde(self).ok().as_ref() == Some(v)
    }
}
impl Serialize for JsValue {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        serde_json::value::RawValue::from_string(stringify(self))
            .map_err(serde::ser::Error::custom)?
            .serialize(s)
    }
}

pub fn from_serde(v: &serde_json::Value) -> JsValue {
    match v {
        serde_json::Value::Null => JsValue::Null,
        serde_json::Value::Bool(b) => JsValue::Bool(*b),
        serde_json::Value::Number(n) => JsValue::Number(n.as_f64().unwrap()),
        serde_json::Value::String(s) => JsValue::String(s.as_str().into()),
        serde_json::Value::Array(a) => JsValue::Array(a.iter().map(from_serde).collect()),
        serde_json::Value::Object(o) => {
            let mut map = Map::new();
            for (k, v) in o {
                map.insert(k, from_serde(v));
            }
            JsValue::Object(map)
        }
    }
}
/// Compatibility explicitly fails on isolated surrogates; callers must keep JsValue instead.
pub fn to_serde(v: &JsValue) -> Result<serde_json::Value, serde_json::Error> {
    serde_json::from_str(&stringify(v))
}
pub fn to_value<T: Serialize + ?Sized>(v: &T) -> JsValue {
    parse(&serde_json::to_string(v).expect("serializable fixture value")).expect("serialized JSON")
}

pub fn quote(s: &JsString) -> String {
    let mut out = String::from("\"");
    let mut i = 0;
    while i < s.units.len() {
        let u = s.units[i];
        match u {
            0x22 => out.push_str("\\\""),
            0x5c => out.push_str("\\\\"),
            8 => out.push_str("\\b"),
            9 => out.push_str("\\t"),
            10 => out.push_str("\\n"),
            12 => out.push_str("\\f"),
            13 => out.push_str("\\r"),
            0..=31 => out.push_str(&format!("\\u{u:04x}")),
            0xd800..=0xdbff => {
                if let Some(low) = s
                    .units
                    .get(i + 1)
                    .filter(|v| (0xdc00..=0xdfff).contains(*v))
                {
                    let code = 0x10000 + ((u as u32 - 0xd800) << 10) + (*low as u32 - 0xdc00);
                    out.push(char::from_u32(code).unwrap());
                    i += 1;
                } else {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
            0xdc00..=0xdfff => out.push_str(&format!("\\u{u:04x}")),
            _ => out.push(char::from_u32(u as u32).unwrap()),
        }
        i += 1;
    }
    out.push('"');
    out
}
fn number(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    if !value.is_finite() {
        return "null".into();
    }
    let e = serde_json::to_string(&value).unwrap();
    let (c, x) = e
        .split_once('e')
        .map(|(c, e)| (c, e.parse::<i32>().unwrap()))
        .unwrap_or((&e, 0));
    let neg = c.starts_with('-');
    let c = c.trim_start_matches('-');
    let before = c.find('.').unwrap_or(c.len()) as i32;
    let mut digits = c.replace('.', "");
    while digits.ends_with('0') && digits.len() > 1 {
        digits.pop();
    }
    let pos = before + x;
    let sign = if neg { "-" } else { "" };
    if value.abs() >= 1e-6 && value.abs() < 1e21 {
        if pos <= 0 {
            format!("{sign}0.{}{digits}", "0".repeat((-pos) as usize))
        } else if pos as usize >= digits.len() {
            format!("{sign}{digits}{}", "0".repeat(pos as usize - digits.len()))
        } else {
            format!(
                "{sign}{}.{}",
                &digits[..pos as usize],
                &digits[pos as usize..]
            )
        }
    } else {
        let rest = if digits.len() > 1 {
            format!(".{}", &digits[1..])
        } else {
            String::new()
        };
        let exp = pos - 1;
        format!(
            "{sign}{}{rest}e{}{exp}",
            &digits[..1],
            if exp >= 0 { "+" } else { "" }
        )
    }
}
pub fn stringify(v: &JsValue) -> String {
    match v {
        JsValue::Null => "null".into(),
        JsValue::Bool(b) => b.to_string(),
        JsValue::Number(n) => number(*n),
        JsValue::String(s) => quote(s),
        JsValue::Array(a) => format!(
            "[{}]",
            a.iter().map(stringify).collect::<Vec<_>>().join(",")
        ),
        JsValue::Object(m) => {
            let mut fields: Vec<_> = m.iter().collect();
            fields.sort_by_key(|(k, _)| {
                k.as_str()
                    .and_then(|s| {
                        s.parse::<u32>()
                            .ok()
                            .filter(|i| *i != u32::MAX && i.to_string() == s)
                    })
                    .map(|i| (0, i))
                    .unwrap_or((1, 0))
            });
            format!(
                "{{{}}}",
                fields
                    .iter()
                    .map(|(k, v)| format!("{}:{}", quote(k), stringify(v)))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
    }
}

#[derive(Clone, Debug)]
pub struct ParseError {
    pub message: String,
}
impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ParseError {}
struct Parser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    i: usize,
}
impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.bytes.len() && b" \n\r\t".contains(&self.bytes[self.i]) {
            self.i += 1;
        }
    }
    fn error(&self, reason: &str) -> ParseError {
        let prefix = &self.text[..self.i.min(self.text.len())];
        let pos = prefix.encode_utf16().count();
        let line = prefix.bytes().filter(|b| *b == b'\n').count() + 1;
        let column = prefix.rsplit('\n').next().unwrap().encode_utf16().count() + 1;
        ParseError {
            message: format!("{reason} in JSON at position {pos} (line {line} column {column})"),
        }
    }
    fn token_error(&self) -> ParseError {
        if self.i >= self.bytes.len() {
            return ParseError {
                message: "Unexpected end of JSON input".into(),
            };
        }
        let token = self.text[self.i..].chars().next().unwrap();
        ParseError {
            message: format!(
                "Unexpected token '{token}', {} is not valid JSON",
                quote(&JsString::from(self.text))
            ),
        }
    }
    fn string(&mut self) -> Result<JsString, ParseError> {
        self.i += 1;
        let mut units = Vec::new();
        while self.i < self.bytes.len() {
            let c = self.bytes[self.i];
            if c == b'"' {
                self.i += 1;
                return Ok(JsString::from_units(units));
            }
            if c == b'\\' {
                self.i += 1;
                let Some(c) = self.bytes.get(self.i).copied() else {
                    return Err(self.error("Unterminated string"));
                };
                self.i += 1;
                match c {
                    b'"' => units.push(0x22),
                    b'\\' => units.push(0x5c),
                    b'/' => units.push(0x2f),
                    b'b' => units.push(8),
                    b'f' => units.push(12),
                    b'n' => units.push(10),
                    b'r' => units.push(13),
                    b't' => units.push(9),
                    b'u' => {
                        let end = self.i + 4;
                        if end > self.bytes.len() {
                            self.i = self.bytes.len();
                            return Err(self.error("Bad Unicode escape"));
                        }
                        let Some(value) = std::str::from_utf8(&self.bytes[self.i..end])
                            .ok()
                            .and_then(|t| u16::from_str_radix(t, 16).ok())
                        else {
                            return Err(self.error("Bad Unicode escape"));
                        };
                        units.push(value);
                        self.i = end;
                    }
                    _ => return Err(self.error("Bad escaped character")),
                }
            } else if c < 32 {
                return Err(self.error("Bad control character in string literal"));
            } else {
                let ch = self.text[self.i..].chars().next().unwrap();
                let mut buf = [0u16; 2];
                units.extend_from_slice(ch.encode_utf16(&mut buf));
                self.i += ch.len_utf8();
            }
        }
        Err(self.error("Unterminated string"))
    }
    fn value(&mut self) -> Result<JsValue, ParseError> {
        self.ws();
        let Some(c) = self.bytes.get(self.i).copied() else {
            return Err(self.token_error());
        };
        match c {
            b'"' => Ok(JsValue::String(self.string()?)),
            b'{' => {
                self.i += 1;
                self.ws();
                let mut o = Map::new();
                if self.bytes.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(JsValue::Object(o));
                }
                loop {
                    self.ws();
                    if self.bytes.get(self.i) != Some(&b'"') {
                        return Err(self.error(if self.bytes.get(self.i) == Some(&b'}') {
                            "Expected double-quoted property name"
                        } else {
                            "Expected property name or '}'"
                        }));
                    }
                    let key = self.string()?;
                    self.ws();
                    if self.bytes.get(self.i) != Some(&b':') {
                        return Err(self.error("Expected ':' after property name"));
                    }
                    self.i += 1;
                    let value = self.value()?;
                    o.insert(key, value);
                    self.ws();
                    match self.bytes.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            break;
                        }
                        _ => return Err(self.error("Expected ',' or '}' after property value")),
                    }
                }
                Ok(JsValue::Object(o))
            }
            b'[' => {
                self.i += 1;
                self.ws();
                let mut a = Vec::new();
                if self.bytes.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(JsValue::Array(a));
                }
                loop {
                    a.push(self.value()?);
                    self.ws();
                    match self.bytes.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            break;
                        }
                        _ => return Err(self.error("Expected ',' or ']' after array element")),
                    }
                }
                Ok(JsValue::Array(a))
            }
            b'n' | b't' | b'f' => {
                let (word, value) = match c {
                    b'n' => ("null", JsValue::Null),
                    b't' => ("true", JsValue::Bool(true)),
                    _ => ("false", JsValue::Bool(false)),
                };
                for byte in word.bytes() {
                    if self.bytes.get(self.i) != Some(&byte) {
                        return Err(self.token_error());
                    }
                    self.i += 1;
                }
                Ok(value)
            }
            b'-' | b'0'..=b'9' => {
                let start = self.i;
                if c == b'-' {
                    self.i += 1;
                }
                if self.bytes.get(self.i) == Some(&b'0') {
                    self.i += 1;
                } else {
                    let before = self.i;
                    while self.bytes.get(self.i).is_some_and(u8::is_ascii_digit) {
                        self.i += 1;
                    }
                    if self.i == before {
                        return Err(self.token_error());
                    }
                }
                if self.bytes.get(self.i) == Some(&b'.') {
                    self.i += 1;
                    let before = self.i;
                    while self.bytes.get(self.i).is_some_and(u8::is_ascii_digit) {
                        self.i += 1;
                    }
                    if self.i == before {
                        return Err(self.token_error());
                    }
                }
                if self
                    .bytes
                    .get(self.i)
                    .is_some_and(|c| *c == b'e' || *c == b'E')
                {
                    self.i += 1;
                    if self
                        .bytes
                        .get(self.i)
                        .is_some_and(|c| *c == b'+' || *c == b'-')
                    {
                        self.i += 1;
                    }
                    let before = self.i;
                    while self.bytes.get(self.i).is_some_and(u8::is_ascii_digit) {
                        self.i += 1;
                    }
                    if self.i == before {
                        return Err(self.token_error());
                    }
                }
                let value = self.text[start..self.i]
                    .parse::<f64>()
                    .map_err(|_| self.token_error())?;
                Ok(JsValue::Number(value))
            }
            _ => Err(self.token_error()),
        }
    }
}
pub fn parse(text: &str) -> Result<JsValue, ParseError> {
    let mut p = Parser {
        text,
        bytes: text.as_bytes(),
        i: 0,
    };
    let result = p.value()?;
    p.ws();
    if p.i != p.bytes.len() {
        return Err(p.error("Unexpected non-whitespace character after JSON"));
    }
    Ok(result)
}

#[macro_export]
macro_rules! js_json {
 ([])=>{$crate::js_json::JsValue::Array(Vec::new())};
 ({})=>{$crate::js_json::JsValue::Object($crate::js_json::Map::new())};
 (null)=>{$crate::js_json::JsValue::Null};
 (true)=>{$crate::js_json::JsValue::Bool(true)};
 (false)=>{$crate::js_json::JsValue::Bool(false)};
 ([$($tokens:tt)*])=>{$crate::js_json::JsValue::Array($crate::js_json!(@array_collect [] $($tokens)*))};
 ({$($tokens:tt)*})=>{{let mut object=$crate::js_json::Map::new();$crate::js_json!(@object object $($tokens)*);$crate::js_json::JsValue::Object(object)}};
 (@array_collect [$($values:expr,)*])=>{vec![$($values),*]};
 (@array_collect [$($values:expr,)*] null $(,$($rest:tt)*)?)=>{$crate::js_json!(@array_collect [$($values,)* $crate::js_json!(null),] $($($rest)*)?)};
 (@array_collect [$($values:expr,)*] {$($v:tt)*} $(,$($rest:tt)*)?)=>{$crate::js_json!(@array_collect [$($values,)* $crate::js_json!({$($v)*}),] $($($rest)*)?)};
 (@array_collect [$($values:expr,)*] [$($v:tt)*] $(,$($rest:tt)*)?)=>{$crate::js_json!(@array_collect [$($values,)* $crate::js_json!([$($v)*]),] $($($rest)*)?)};
 (@array_collect [$($values:expr,)*] $v:expr $(,$($rest:tt)*)?)=>{$crate::js_json!(@array_collect [$($values,)* $crate::js_json!($v),] $($($rest)*)?)};
 (@object $o:ident)=>{};
 (@object $o:ident $key:tt : null $(,$($rest:tt)*)?)=>{$o.insert($key,$crate::js_json!(null));$crate::js_json!(@object $o $($($rest)*)?);};
 (@object $o:ident $key:tt : {$($v:tt)*} $(,$($rest:tt)*)?)=>{$o.insert($key,$crate::js_json!({$($v)*}));$crate::js_json!(@object $o $($($rest)*)?);};
 (@object $o:ident $key:tt : [$($v:tt)*] $(,$($rest:tt)*)?)=>{$o.insert($key,$crate::js_json!([$($v)*]));$crate::js_json!(@object $o $($($rest)*)?);};
 (@object $o:ident $key:tt : $v:expr $(,$($rest:tt)*)?)=>{$o.insert($key,$crate::js_json!($v));$crate::js_json!(@object $o $($($rest)*)?);};
 ($v:expr)=>{$crate::js_json::to_value(&$v)};
}
