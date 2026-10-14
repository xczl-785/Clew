//! Pi fixed-version behavior port. Pi and partial-json MIT notices are in LICENSES.
use crate::js_json as json;
use crate::js_json::{JsString, Map, Value};
use std::collections::HashMap;
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn j(v: &Value) -> JsString {
    v.as_js_string().cloned().unwrap_or_else(|| "".into())
}
fn js_join(parts: &[JsString], separator: &str) -> JsString {
    let mut units = Vec::new();
    let separator: Vec<_> = separator.encode_utf16().collect();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            units.extend_from_slice(&separator);
        }
        units.extend_from_slice(part.units());
    }
    JsString::from_units(units)
}
fn sanitized(v: &Value) -> Value {
    Value::String(j(v).sanitized())
}
fn a(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn n(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}
fn number(v: f64) -> Value {
    if v == 0.0 {
        json!(0)
    } else if v.fract() == 0.0 && v.abs() < i64::MAX as f64 {
        json!(v as i64)
    } else {
        json!(v)
    }
}
fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::String(t) => !t.is_empty(),
        Value::Number(_) => n(v) != 0.0,
        _ => true,
    }
}
fn flag(v: &Value, k: &str, d: bool) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(d)
}
fn overlay(mut v: Value, w: &Value) -> Value {
    if let Some(o) = w.as_object() {
        for (k, x) in o {
            v[k] = x.clone();
        }
    }
    v
}
#[derive(Debug)]
pub struct ConversionError {
    pub name: &'static str,
    pub message: String,
}
impl From<String> for ConversionError {
    fn from(message: String) -> Self {
        Self {
            name: "Error",
            message,
        }
    }
}
impl From<ConversionError> for String {
    fn from(error: ConversionError) -> Self {
        error.message
    }
}
fn fresh(m: &Value, now: &Value) -> Value {
    json!({"role":"assistant","content":[],"api":m["api"],"provider":m["provider"],"model":m["id"],"usage":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"totalTokens":0,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},"stopReason":"pending","timestamp":now})
}
pub fn js_stringify(v: &Value) -> String {
    crate::js_json::stringify(v)
}
fn short_hash(t: &str) -> String {
    short_hash_js(&JsString::from(t))
}
fn short_hash_js(t: &JsString) -> String {
    let (mut x, mut y) = (0xdeadbeefu32, 0x41c6ce57u32);
    for c in t.units().iter().copied() {
        x = (x ^ c as u32).wrapping_mul(2654435761);
        y = (y ^ c as u32).wrapping_mul(1597334677);
    }
    x = (x ^ (x >> 16)).wrapping_mul(2246822507) ^ (y ^ (y >> 13)).wrapping_mul(3266489909);
    y = (y ^ (y >> 16)).wrapping_mul(2246822507) ^ (x ^ (x >> 13)).wrapping_mul(3266489909);
    fn base(mut n: u32) -> String {
        let mut b = Vec::new();
        loop {
            b.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize] as char);
            n /= 36;
            if n == 0 {
                break;
            }
        }
        b.iter().rev().collect()
    }
    format!("{}{}", base(y), base(x))
}
fn repair(t: &str) -> String {
    let c: Vec<_> = t.chars().collect();
    let (mut i, mut inside, mut out) = (0, false, String::new());
    while i < c.len() {
        let x = c[i];
        if !inside {
            inside = x == '"';
            out.push(x);
            i += 1;
            continue;
        }
        if x == '"' {
            inside = false;
            out.push(x);
            i += 1;
            continue;
        }
        if x == '\\' {
            if i + 1 == c.len() {
                out.push_str("\\\\");
                i += 1;
                continue;
            }
            if c[i + 1] == 'u'
                && i + 5 < c.len()
                && c[i + 2..i + 6].iter().all(char::is_ascii_hexdigit)
            {
                out.extend(c[i..i + 6].iter());
                i += 6;
                continue;
            }
            if "\"\\/bfnrtu".contains(c[i + 1]) {
                out.push(x);
                out.push(c[i + 1]);
                i += 2;
                continue;
            }
            out.push_str("\\\\");
            i += 1;
            continue;
        }
        if (x as u32) <= 31 {
            let e = js_stringify(&json!(x.to_string()));
            out.push_str(&e[1..e.len() - 1]);
        } else {
            out.push(x);
        }
        i += 1;
    }
    out
}
// ALL-mode partial-json 0.1.7: malformed object/array tails return the parsed prefix.
struct Partial<'a> {
    t: &'a str,
    i: usize,
    nonfinite: bool,
}
impl Partial<'_> {
    fn ws(&mut self) {
        while self.i < self.t.len() && b" \n\r\t".contains(&self.t.as_bytes()[self.i]) {
            self.i += 1;
        }
    }
    fn string(&mut self) -> Result<Value, ()> {
        let start = self.i;
        self.i += 1;
        let mut escaped = false;
        while self.i < self.t.len() {
            let c = self.t.as_bytes()[self.i];
            if c == b'"' && !escaped {
                self.i += 1;
                return crate::js_json::parse(&self.t[start..self.i]).map_err(|_| ());
            }
            escaped = if c == b'\\' { !escaped } else { false };
            self.i += 1;
        }
        let end = self.i - usize::from(escaped);
        crate::js_json::parse(&format!("{}\"", &self.t[start..end]))
            .map_err(|_| ())
            .or_else(|_| {
                let end = self.t.rfind('\\').ok_or(())?;
                crate::js_json::parse(&format!("{}\"", &self.t[start..end])).map_err(|_| ())
            })
    }
    fn any(&mut self) -> Result<Value, ()> {
        self.ws();
        if self.i >= self.t.len() {
            return Err(());
        }
        match self.t.as_bytes()[self.i] {
            b'"' => self.string(),
            b'{' => {
                self.i += 1;
                let mut o = Map::new();
                loop {
                    self.ws();
                    if self.i >= self.t.len() {
                        break;
                    }
                    if self.t.as_bytes()[self.i] == b'}' {
                        self.i += 1;
                        break;
                    }
                    let Ok(k) = self.string() else { break };
                    self.ws();
                    self.i += 1;
                    let Ok(v) = self.any() else { break };
                    if k != "__proto__" {
                        o.insert(k.as_js_string().unwrap().clone(), v);
                    }
                    self.ws();
                    if self.i < self.t.len() && self.t.as_bytes()[self.i] == b',' {
                        self.i += 1;
                    }
                }
                Ok(Value::Object(o))
            }
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                loop {
                    if self.i < self.t.len() && self.t.as_bytes()[self.i] == b']' {
                        self.i += 1;
                        break;
                    }
                    let Ok(x) = self.any() else { break };
                    v.push(x);
                    self.ws();
                    if self.i < self.t.len() && self.t.as_bytes()[self.i] == b',' {
                        self.i += 1;
                    }
                }
                Ok(json!(v))
            }
            _ => {
                let tail = &self.t[self.i..];
                for (w, v) in [
                    ("null", Value::Null),
                    ("true", json!(true)),
                    ("false", json!(false)),
                    ("Infinity", Value::Null),
                    ("-Infinity", Value::Null),
                    ("NaN", Value::Null),
                ] {
                    if tail.starts_with(w)
                        || (w.starts_with(tail) && (w != "-Infinity" || tail.len() > 1))
                    {
                        self.i += w.len();
                        self.nonfinite = matches!(w, "Infinity" | "-Infinity" | "NaN");
                        return Ok(v);
                    }
                }
                let start = self.i;
                if start == 0 {
                    self.i = self.t.len();
                } else {
                    while self.i < self.t.len() && !b",]}".contains(&self.t.as_bytes()[self.i]) {
                        self.i += 1;
                    }
                }
                let raw = &self.t[start..self.i];
                crate::js_json::parse(raw).map_err(|_| ()).or_else(|_| {
                    let end = raw.rfind('e').ok_or(())?;
                    crate::js_json::parse(&raw[..end]).map_err(|_| ())
                })
            }
        }
    }
}
fn parse_partial(t: &str) -> Value {
    if t.trim().is_empty() {
        return json!({});
    }
    let r = repair(t);
    for raw in [t, r.as_str()] {
        if let Ok(v) = crate::js_json::parse(raw) {
            return v;
        }
    }
    for raw in [t, r.as_str()] {
        let mut parser = Partial {
            t: raw.trim(),
            i: 0,
            nonfinite: false,
        };
        if let Ok(v) = parser.any() {
            return if v.is_null() && !parser.nonfinite {
                json!({})
            } else {
                v
            };
        }
    }
    json!({})
}
#[derive(Clone)]
struct Slot {
    index: usize,
    kind: &'static str,
}
struct Reducer {
    output: Value,
    events: Vec<Value>,
    slots: HashMap<String, Slot>,
    reasoning: HashMap<String, usize>,
    terminal: bool,
    model: Value,
    options: Value,
    tier: bool,
    hooks: Box<dyn ResponseHooks>,
}
impl Reducer {
    fn emit(&mut self, event: Value) {
        self.hooks.on_emit(&event);
        self.events.push(event);
    }
    fn push(&mut self, mut event: Value) {
        event["partial"] = self.output.clone();
        self.emit(event);
    }
    fn phase(&mut self, item: &Value) {
        if item["type"] == "message" && item["phase"] == "final_answer" {
            self.output["stopReason"] = json!("stop");
        }
    }
    fn create(&mut self, key: &str, item: &Value) -> Option<Slot> {
        let (kind, mut b) = match s(&item["type"]) {
            "reasoning" => ("thinking", json!({"type":"thinking","thinking":""})),
            "message" => {
                self.phase(item);
                ("text", json!({"type":"text","text":""}))
            }
            "function_call" => (
                "toolCall",
                json!({"type":"toolCall","id":format!("{}|{}",s(&item["call_id"]),s(&item["id"])),"name":item["name"],"arguments":{},"partialJson":s(&item["arguments"])}),
            ),
            "custom_tool_call" => {
                let p = self.options["grammarToolInputProperties"]
                    .get(s(&item["name"]))
                    .and_then(Value::as_str)
                    .unwrap_or("input");
                (
                    "toolCall",
                    json!({"type":"toolCall","id":format!("{}|{}",s(&item["call_id"]),s(&item["id"])),"name":item["name"],"arguments":{p:s(&item["input"])},"customInput":{"property":p,"jsonBuffer":{"input":"","started":false,"closed":false}}}),
                )
            }
            _ => return None,
        };
        if kind == "toolCall"
            && let Some(v) = item.get("namespace")
        {
            b["namespace"] = v.clone();
        }
        let index = a(&self.output["content"]).len();
        self.output["content"].as_array_mut().unwrap().push(b);
        let slot = Slot { index, kind };
        self.slots.insert(key.into(), slot.clone());
        self.push(json!({"type":match kind{"thinking"=>"thinking_start","text"=>"text_start",_=>"toolcall_start"},"contentIndex":index}));
        Some(slot)
    }
    fn custom(&mut self, i: usize, next: &str, close: bool) -> Result<Option<String>, String> {
        let b = &mut self.output["content"][i];
        let p = s(&b["customInput"]["property"]).to_string();
        let prev = s(&b["customInput"]["jsonBuffer"]["input"]).to_string();
        if truth(&b["customInput"]["jsonBuffer"]["closed"]) {
            if close && next == prev {
                return Ok(None);
            }
            return Err(format!(
                "grammar tool input for property \"{p}\" changed after it was closed"
            ));
        }
        if !next.starts_with(&prev) {
            return Err(format!(
                "grammar tool input for property \"{p}\" changed non-monotonically"
            ));
        }
        let tail = &next[prev.len()..];
        if !close && tail.is_empty() {
            return Ok(None);
        }
        let mut delta = String::new();
        if !truth(&b["customInput"]["jsonBuffer"]["started"]) {
            delta.push_str(&format!("{{{}:\"", js_stringify(&json!(p))));
            b["customInput"]["jsonBuffer"]["started"] = json!(true);
        }
        let enc = js_stringify(&json!(tail));
        delta.push_str(&enc[1..enc.len() - 1]);
        b["customInput"]["jsonBuffer"]["input"] = json!(next);
        if close {
            delta.push_str("\"}");
            b["customInput"]["jsonBuffer"]["closed"] = json!(true);
        }
        b["arguments"] = json!({p:next});
        Ok(Some(delta))
    }
    fn finalize(&mut self, r: &Value) -> Result<(), String> {
        self.terminal = true;
        for item in a(&r["output"]) {
            if item["type"] == "reasoning"
                && truth(&item["encrypted_content"])
                && let Some(i) = self.reasoning.get(s(&item["id"]))
            {
                let b = &mut self.output["content"][*i];
                if let Ok(mut sig) = crate::js_json::parse(s(&b["thinkingSignature"]))
                    && !truth(&sig["encrypted_content"])
                {
                    sig["encrypted_content"] = item["encrypted_content"].clone();
                    b["thinkingSignature"] = json!(js_stringify(&sig));
                }
            }
        }
        if truth(&r["id"]) {
            self.output["responseId"] = r["id"].clone();
        }
        if truth(&r["usage"]) {
            let u = &r["usage"];
            let cr = n(&u["input_tokens_details"]["cached_tokens"]);
            let cw = n(&u["input_tokens_details"]["cache_write_tokens"]);
            self.output["usage"] = json!({"input":number((n(&u["input_tokens"])-cr-cw).max(0.0)),"output":number(n(&u["output_tokens"])),"cacheRead":number(cr),"cacheWrite":number(cw),"reasoning":number(n(&u["output_tokens_details"]["reasoning_tokens"])),"totalTokens":number(n(&u["total_tokens"])),"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}});
        }
        cost(&self.model, &mut self.output["usage"]);
        if self.tier {
            let tier = r
                .get("service_tier")
                .filter(|v| !v.is_null())
                .unwrap_or(&self.options["serviceTier"]);
            let m = match s(tier) {
                "flex" => 0.5,
                "priority" | "fast" => {
                    if self.model["id"] == "gpt-5.5" {
                        2.5
                    } else {
                        2.0
                    }
                }
                _ => 1.0,
            };
            if m != 1.0 {
                let c = &mut self.output["usage"]["cost"];
                for k in ["input", "output", "cacheRead", "cacheWrite"] {
                    c[k] = number(n(&c[k]) * m);
                }
                c["total"] = number(
                    n(&c["input"]) + n(&c["output"]) + n(&c["cacheRead"]) + n(&c["cacheWrite"]),
                );
            }
        }
        let status = s(&r["status"]);
        let reason = s(&r["incomplete_details"]["reason"]);
        if !reason.is_empty() {
            self.output["rawStopReason"] = json!(format!("{status}.{reason}"));
        } else if let Some(v) = r.get("status") {
            self.output["rawStopReason"] = v.clone();
        } else {
            self.output.as_object_mut().unwrap().remove("rawStopReason");
        }
        self.output.as_object_mut().unwrap().remove("errorMessage");
        let stop = match status {
            "" | "completed" | "in_progress" | "queued" => "stop",
            "cancelled" | "failed" => "error",
            "incomplete" if reason == "max_output_tokens" => "length",
            "incomplete" => {
                self.output["errorMessage"] = json!(if reason.is_empty() {
                    "Response incomplete without a provider reason".to_string()
                } else {
                    format!("Response incomplete: {reason}")
                });
                "error"
            }
            _ => return Err(format!("Unhandled stop reason: {status}")),
        };
        self.output["stopReason"] = json!(if stop == "stop"
            && a(&self.output["content"])
                .iter()
                .any(|b| b["type"] == "toolCall")
        {
            "toolUse"
        } else {
            stop
        });
        Ok(())
    }
    fn process(&mut self, events: &[Value]) -> Result<(), String> {
        self.process_slice(events, true)
    }
    fn process_slice(&mut self, events: &[Value], complete: bool) -> Result<(), String> {
        for e in events {
            self.hooks.on_provider_event(e, &self.model)?;
            let key = e
                .get("output_index")
                .map(js_stringify)
                .unwrap_or("undefined".into());
            let ty = s(&e["type"]);
            match ty {
                "response.created" => self.output["responseId"] = e["response"]["id"].clone(),
                "response.output_item.added" => {
                    self.create(&key, &e["item"]);
                }
                "response.reasoning_summary_text.delta"
                | "response.reasoning_text.delta"
                | "response.reasoning_summary_part.done"
                | "response.output_text.delta"
                | "response.refusal.delta" => {
                    let thinking = ty.starts_with("response.reasoning");
                    let Some(slot) = self
                        .slots
                        .get(&key)
                        .filter(|x| x.kind == if thinking { "thinking" } else { "text" })
                        .cloned()
                    else {
                        continue;
                    };
                    let delta = if ty.ends_with("part.done") {
                        JsString::from("\n\n")
                    } else {
                        j(&e["delta"])
                    };
                    let f = if thinking { "thinking" } else { "text" };
                    self.output["content"][slot.index][f] = json!(js_join(
                        &[j(&self.output["content"][slot.index][f]), delta.clone()],
                        ""
                    ));
                    self.push(json!({"type":if thinking{"thinking_delta"}else{"text_delta"},"contentIndex":slot.index,"delta":delta}));
                }
                "response.function_call_arguments.delta"
                | "response.function_call_arguments.done" => {
                    let Some(slot) = self
                        .slots
                        .get(&key)
                        .filter(|x| x.kind == "toolCall")
                        .cloned()
                    else {
                        continue;
                    };
                    let b = &mut self.output["content"][slot.index];
                    if b.get("partialJson").is_none() {
                        continue;
                    }
                    let prev = s(&b["partialJson"]).to_string();
                    let next = if ty.ends_with(".delta") {
                        format!("{prev}{}", s(&e["delta"]))
                    } else {
                        s(&e["arguments"]).to_string()
                    };
                    b["partialJson"] = json!(next);
                    b["arguments"] = parse_partial(&next);
                    let d = if ty.ends_with(".delta") {
                        Some(s(&e["delta"]).to_string())
                    } else {
                        next.strip_prefix(&prev)
                            .filter(|t| !t.is_empty())
                            .map(str::to_string)
                    };
                    if let Some(d) = d {
                        self.push(
                            json!({"type":"toolcall_delta","contentIndex":slot.index,"delta":d}),
                        );
                    }
                }
                "response.custom_tool_call_input.delta"
                | "response.custom_tool_call_input.done" => {
                    let Some(slot) = self
                        .slots
                        .get(&key)
                        .filter(|x| x.kind == "toolCall")
                        .cloned()
                    else {
                        continue;
                    };
                    let b = &self.output["content"][slot.index];
                    if b.get("customInput").is_none() {
                        continue;
                    }
                    let p = s(&b["customInput"]["property"]);
                    let close = ty.ends_with(".done");
                    let next = if close {
                        s(&e["input"]).into()
                    } else {
                        format!("{}{}", s(&b["arguments"][p]), s(&e["delta"]))
                    };
                    if let Some(d) = self.custom(slot.index, &next, close)? {
                        self.push(
                            json!({"type":"toolcall_delta","contentIndex":slot.index,"delta":d}),
                        );
                    }
                }
                "response.output_item.done" => {
                    let item = &e["item"];
                    self.phase(item);
                    let slot = self
                        .slots
                        .get(&key)
                        .cloned()
                        .or_else(|| self.create(&key, item));
                    let Some(slot) = slot else { continue };
                    let i = slot.index;
                    match s(&item["type"]) {
                        "reasoning" if slot.kind == "thinking" => {
                            let summary = js_join(
                                &a(&item["summary"])
                                    .iter()
                                    .map(|v| j(&v["text"]))
                                    .collect::<Vec<_>>(),
                                "\n\n",
                            );
                            let content = js_join(
                                &a(&item["content"])
                                    .iter()
                                    .map(|v| j(&v["text"]))
                                    .collect::<Vec<_>>(),
                                "\n\n",
                            );
                            let text = if !summary.is_empty() {
                                summary
                            } else if !content.is_empty() {
                                content
                            } else {
                                j(&self.output["content"][i]["thinking"])
                            };
                            self.output["content"][i]["thinking"] = json!(text);
                            self.output["content"][i]["thinkingSignature"] =
                                json!(js_stringify(item));
                            self.reasoning.insert(s(&item["id"]).into(), i);
                            self.push(
                                json!({"type":"thinking_end","contentIndex":i,"content":text}),
                            );
                            self.slots.remove(&key);
                        }
                        "message" if slot.kind == "text" => {
                            let text = js_join(
                                &a(&item["content"])
                                    .iter()
                                    .map(|c| {
                                        if c["type"] == "output_text" {
                                            j(&c["text"])
                                        } else {
                                            j(&c["refusal"])
                                        }
                                    })
                                    .collect::<Vec<_>>(),
                                "",
                            );
                            self.output["content"][i]["text"] = json!(text);
                            let mut sig = json!({"v":1,"id":item["id"]});
                            if truth(&item["phase"]) {
                                sig["phase"] = item["phase"].clone();
                            }
                            self.output["content"][i]["textSignature"] = json!(js_stringify(&sig));
                            self.push(json!({"type":"text_end","contentIndex":i,"content":text}));
                            self.slots.remove(&key);
                        }
                        "function_call"
                            if slot.kind == "toolCall"
                                && self.output["content"][i].get("partialJson").is_some() =>
                        {
                            let b = &mut self.output["content"][i];
                            let raw = if truth(&item["arguments"]) {
                                s(&item["arguments"])
                            } else if truth(&b["partialJson"]) {
                                s(&b["partialJson"])
                            } else {
                                "{}"
                            };
                            b["arguments"] = parse_partial(raw);
                            if let Some(v) = item.get("namespace") {
                                b["namespace"] = v.clone();
                            }
                            b.as_object_mut().unwrap().remove("partialJson");
                            let tool = b.clone();
                            self.push(
                                json!({"type":"toolcall_end","contentIndex":i,"toolCall":tool}),
                            );
                            self.slots.remove(&key);
                        }
                        "custom_tool_call"
                            if slot.kind == "toolCall"
                                && self.output["content"][i].get("customInput").is_some() =>
                        {
                            let b = &self.output["content"][i];
                            let p = s(&b["customInput"]["property"]);
                            let next = item
                                .get("input")
                                .filter(|v| !v.is_null())
                                .map(|v| s(v).to_string())
                                .unwrap_or_else(|| s(&b["arguments"][p]).into());
                            if let Some(d) = self.custom(i, &next, true)? {
                                self.push(
                                    json!({"type":"toolcall_delta","contentIndex":i,"delta":d}),
                                );
                            }
                            let b = &mut self.output["content"][i];
                            if let Some(v) = item.get("namespace") {
                                b["namespace"] = v.clone();
                            }
                            b.as_object_mut().unwrap().remove("customInput");
                            let tool = b.clone();
                            self.push(
                                json!({"type":"toolcall_end","contentIndex":i,"toolCall":tool}),
                            );
                            self.slots.remove(&key);
                        }
                        _ => {}
                    }
                }
                "response.completed" | "response.incomplete" => self.finalize(&e["response"])?,
                "error" => {
                    return Err(format!(
                        "Error Code {}: {}",
                        s(&e["code"]),
                        s(&e["message"])
                    ));
                }
                "response.failed" => {
                    self.terminal = true;
                    if let Some(v) = e["response"].get("status") {
                        self.output["rawStopReason"] = v.clone();
                    }
                    let error = &e["response"]["error"];
                    let reason = s(&e["response"]["incomplete_details"]["reason"]);
                    return Err(if truth(error) {
                        format!(
                            "{}: {}",
                            if truth(&error["code"]) {
                                s(&error["code"])
                            } else {
                                "unknown"
                            },
                            if truth(&error["message"]) {
                                s(&error["message"])
                            } else {
                                "no message"
                            }
                        )
                    } else if !reason.is_empty() {
                        format!("incomplete: {reason}")
                    } else {
                        "Unknown error (no error details in response)".into()
                    });
                }
                _ => {}
            }
        }
        if !complete {
            return Ok(());
        }
        if !self.terminal {
            return Err("OpenAI Responses stream ended before a terminal response event".into());
        }
        if self.output["stopReason"] == "toolUse" {
            for b in a(&self.output["content"]) {
                if b["type"] == "toolCall"
                    && (b.get("partialJson").is_some() || b.get("customInput").is_some())
                {
                    return Err(format!(
                        "OpenAI Responses stream completed with an unfinished tool call: {} ({})",
                        s(&b["name"]),
                        s(&b["id"])
                    ));
                }
            }
        }
        Ok(())
    }
}
fn cost(model: &Value, u: &mut Value) {
    let input = n(&u["input"]) + n(&u["cacheRead"]) + n(&u["cacheWrite"]);
    let mut rates = &model["cost"];
    let mut threshold = -1.0;
    for t in a(&model["cost"]["tiers"]) {
        let v = n(&t["inputTokensAbove"]);
        if input > v && v > threshold {
            rates = t;
            threshold = v;
        }
    }
    let long = n(&u["cacheWrite1h"]);
    u["cost"] = json!({"input":number(n(&rates["input"])/1e6*n(&u["input"])),"output":number(n(&rates["output"])/1e6*n(&u["output"])),"cacheRead":number(n(&rates["cacheRead"])/1e6*n(&u["cacheRead"])),"cacheWrite":number((n(&rates["cacheWrite"])*(n(&u["cacheWrite"])-long)+n(&rates["input"])*2.0*long)/1e6)});
    u["cost"]["total"] = number(
        n(&u["cost"]["input"])
            + n(&u["cost"]["output"])
            + n(&u["cost"]["cacheRead"])
            + n(&u["cost"]["cacheWrite"]),
    );
}
fn text_content(v: &Value) -> JsString {
    if let Some(t) = v.as_js_string() {
        return t.clone();
    }
    js_join(
        &a(v)
            .iter()
            .filter(|b| b["type"] == "text")
            .map(|b| j(&b["text"]))
            .collect::<Vec<_>>(),
        "\n",
    )
}
fn system_text(m: &Value, update: bool) -> JsString {
    let mut parts = vec![text_content(&m["content"])];
    if let Some(sections) = m["sections"].as_object() {
        for (k, v) in sections {
            if update {
                parts.push(if v.is_null() {
                    js_join(
                        &[
                            "Removed system prompt section \"".into(),
                            k.clone(),
                            "\".".into(),
                        ],
                        "",
                    )
                } else {
                    js_join(
                        &[
                            "Updated system prompt section \"".into(),
                            k.clone(),
                            "\":\n\n".into(),
                            j(v),
                        ],
                        "",
                    )
                });
            } else if !v.is_null() {
                parts.push(j(v));
            }
        }
    }
    js_join(
        &parts
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>(),
        "\n\n",
    )
}
fn set_named(v: &mut Vec<Value>, tool: &Value) {
    if let Some(i) = v.iter().position(|x| x["name"] == tool["name"]) {
        v[i] = tool.clone();
    } else {
        v.push(tool.clone());
    }
}
fn current_tools(messages: &[Value]) -> Vec<Value> {
    let mut tools = Vec::new();
    for m in messages.iter().filter(|m| m["role"] == "system") {
        for t in a(&m["toolsRemoved"]) {
            tools.retain(|x: &Value| x["name"] != t["name"]);
        }
        for t in a(&m["toolsAdded"]) {
            set_named(&mut tools, t);
        }
    }
    tools
}
fn additions_anchor(messages: &[Value], enabled: bool) -> bool {
    if !enabled {
        return false;
    }
    let mut names = Vec::new();
    for m in messages.iter().filter(|m| m["role"] == "system") {
        if !a(&m["toolsRemoved"]).is_empty() {
            return false;
        }
        for t in a(&m["toolsAdded"]) {
            let name = s(&t["name"]);
            if names.contains(&name) {
                return false;
            }
            names.push(name);
        }
    }
    true
}
fn resolve_messages(context: &Value, mid: bool) -> Vec<Value> {
    let original = a(&context["messages"]);
    if mid {
        return original.to_vec();
    }
    let mut content = Vec::new();
    let mut sections = Map::new();
    let mut timestamp = None;
    for m in original.iter().filter(|m| m["role"] == "system") {
        if timestamp.is_none() {
            timestamp = m.get("timestamp").filter(|v| !v.is_null()).cloned();
        }
        let text = text_content(&m["content"]);
        if !text.is_empty() {
            content.push(text);
        }
        if let Some(o) = m["sections"].as_object() {
            for (k, v) in o {
                if v.is_null() {
                    sections.shift_remove(k);
                } else {
                    sections.insert(k, v.clone());
                }
            }
        }
    }
    let tools = current_tools(original);
    let mut out = Vec::new();
    if timestamp.is_some() || !tools.is_empty() {
        let mut head = json!({"role":"system","content":js_join(&content, "\n\n"),"timestamp":timestamp.unwrap_or(json!(0))});
        if !sections.is_empty() {
            head["sections"] = json!(sections);
        }
        if !tools.is_empty() {
            head["toolsAdded"] = json!(tools);
        }
        out.push(head);
    }
    out.extend(original.iter().filter(|m| m["role"] != "system").cloned());
    out
}
fn supports_image(m: &Value) -> bool {
    a(&m["input"]).iter().any(|v| v == "image")
}
fn normalize_id_part(t: &str) -> String {
    t.encode_utf16()
        .map(|c| {
            if c <= 127 && (c as u8).is_ascii_alphanumeric() || c == b'_' as u16 || c == b'-' as u16
            {
                c as u8 as char
            } else {
                '_'
            }
        })
        .take(64)
        .collect::<String>()
        .trim_end_matches('_')
        .into()
}
fn transform(messages: Vec<Value>, model: &Value, allowed: &[Value], now: &Value) -> Vec<Value> {
    let mut id_map = HashMap::new();
    let mut first = Vec::new();
    for mut m in messages {
        if m["content"].is_null() {
            m["content"] = json!([]);
        }
        if !supports_image(model)
            && (m["role"] == "user" || m["role"] == "toolResult")
            && m["content"].is_array()
        {
            let placeholder = if m["role"] == "user" {
                "(image omitted: model does not support images)"
            } else {
                "(tool image omitted: model does not support images)"
            };
            let mut v = Vec::new();
            let mut prev = false;
            for b in a(&m["content"]) {
                if b["type"] == "image" {
                    if !prev {
                        v.push(json!({"type":"text","text":placeholder}));
                    }
                    prev = true;
                } else {
                    v.push(b.clone());
                    prev = b["text"] == placeholder;
                }
            }
            m["content"] = json!(v);
        }
        if m["role"] == "toolResult" {
            if let Some(id) = id_map.get(s(&m["toolCallId"])) {
                m["toolCallId"] = json!(id);
            }
        } else if m["role"] == "assistant" {
            let same = m["provider"] == model["provider"]
                && m["api"] == model["api"]
                && m["model"] == model["id"];
            let mut content = Vec::new();
            for b in a(&m["content"]) {
                match s(&b["type"]) {
                    "thinking" => {
                        if truth(&b["redacted"]) {
                            if same {
                                content.push(b.clone());
                            }
                        } else if same && truth(&b["thinkingSignature"]) {
                            content.push(b.clone());
                        } else if !j(&b["thinking"]).is_blank() {
                            content.push(if same {
                                b.clone()
                            } else {
                                json!({"type":"text","text":b["thinking"]})
                            });
                        }
                    }
                    "text" => content.push(if same {
                        b.clone()
                    } else {
                        json!({"type":"text","text":b["text"]})
                    }),
                    "toolCall" => {
                        let mut b = b.clone();
                        if !same {
                            b.as_object_mut().unwrap().remove("thoughtSignature");
                            let id = s(&b["id"]).to_string();
                            let next = if allowed.iter().any(|p| p == &model["provider"])
                                && id.contains('|')
                            {
                                let mut parts = id.split('|');
                                let call = normalize_id_part(parts.next().unwrap());
                                let item = parts.next().unwrap_or("");
                                let mut item = if m["provider"] != model["provider"]
                                    || m["api"] != model["api"]
                                {
                                    format!("fc_{}", short_hash(item))
                                } else {
                                    normalize_id_part(item)
                                };
                                if !item.starts_with("fc_") {
                                    item = normalize_id_part(&format!("fc_{item}"));
                                }
                                format!("{call}|{item}")
                            } else {
                                normalize_id_part(&id)
                            };
                            if next != id {
                                id_map.insert(id, next.clone());
                                b["id"] = json!(next);
                            }
                        }
                        content.push(b);
                    }
                    _ => content.push(b.clone()),
                }
            }
            m["content"] = json!(content);
        }
        first.push(m);
    }
    let (mut out, mut pending, mut existing, mut held) = (
        Vec::new(),
        Vec::<Value>::new(),
        Vec::<String>::new(),
        Vec::new(),
    );
    fn close(
        out: &mut Vec<Value>,
        pending: &mut Vec<Value>,
        existing: &mut Vec<String>,
        held: &mut Vec<Value>,
        now: &Value,
    ) {
        for tc in pending.drain(..) {
            if !existing.iter().any(|id| id == s(&tc["id"])) {
                out.push(json!({"role":"toolResult","toolCallId":tc["id"],"toolName":tc["name"],"content":[{"type":"text","text":"No result provided"}],"isError":true,"timestamp":now}));
            }
        }
        existing.clear();
        out.append(held);
    }
    for m in first {
        match s(&m["role"]) {
            "assistant" => {
                close(&mut out, &mut pending, &mut existing, &mut held, now);
                if m["stopReason"] == "error" || m["stopReason"] == "aborted" {
                    continue;
                }
                pending = a(&m["content"])
                    .iter()
                    .filter(|b| b["type"] == "toolCall")
                    .cloned()
                    .collect();
                out.push(m);
            }
            "toolResult" => {
                existing.push(s(&m["toolCallId"]).into());
                out.push(m);
            }
            "system" if !pending.is_empty() => held.push(m),
            "user" => {
                close(&mut out, &mut pending, &mut existing, &mut held, now);
                out.push(m);
            }
            _ => out.push(m),
        }
    }
    close(&mut out, &mut pending, &mut existing, &mut held, now);
    out
}
fn allows_null(v: &Value) -> bool {
    v["type"] == "null"
        || a(&v["type"]).iter().any(|t| t == "null")
        || v.get("const").is_some_and(Value::is_null)
        || a(&v["enum"]).iter().any(Value::is_null)
        || a(&v["anyOf"]).iter().any(allows_null)
}
fn structured(v: &Value) -> bool {
    v["type"] == "object"
        || v["type"] == "array"
        || a(&v["type"]).iter().any(|t| t == "object" || t == "array")
        || v.get("properties").is_some()
        || v.get("items").is_some()
}
fn strict_node(v: &mut Value) -> Result<(), String> {
    if !v.is_object() {
        return Err("boolean schemas are unsupported".into());
    }
    for k in [
        "$ref",
        "$defs",
        "definitions",
        "allOf",
        "oneOf",
        "patternProperties",
        "dependentSchemas",
        "dependencies",
        "unevaluatedProperties",
        "propertyNames",
        "contains",
        "prefixItems",
        "not",
        "if",
        "then",
        "else",
    ] {
        if v.get(k).is_some() {
            return Err(format!("{k} schemas are unsupported"));
        }
    }
    if let Some(union) = v.get_mut("anyOf") {
        let Some(variants) = union.as_array_mut().filter(|v| !v.is_empty()) else {
            return Err("anyOf must contain at least one schema".into());
        };
        for variant in variants {
            if structured(variant) {
                return Err("object and array unions are unsupported".into());
            }
            strict_node(variant)?;
        }
    }
    if let Some(items) = v.get_mut("items") {
        if items.is_array() {
            return Err("tuple schemas are unsupported".into());
        }
        strict_node(items)?;
    }
    if v.get("properties").is_some() && v["type"] != "object" {
        return Err("properties require type object".into());
    }
    if v["type"] != "object" {
        return Ok(());
    }
    if v.get("additionalProperties").is_some_and(|x| *x != false) {
        return Err("schema-valued or true additionalProperties is unsupported".into());
    }
    if v.get("properties").is_some_and(|x| !x.is_object()) {
        return Err("object properties must be a schema map".into());
    }
    if v.get("required")
        .is_some_and(|x| !x.is_array() || a(x).iter().any(|k| !k.is_string()))
    {
        return Err("object required must be a string array".into());
    }
    let names = v["properties"]
        .as_object()
        .map(|m| m.keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    let required = a(&v["required"]).to_vec();
    if required.iter().any(|k| !names.iter().any(|n| n == s(k))) {
        return Err("required contains an unknown property".into());
    }
    for k in &names {
        let p = &mut v["properties"][k];
        strict_node(p)?;
        if !required.iter().any(|x| k == s(x)) && !allows_null(p) {
            *p = json!({"anyOf":[p.clone(),{"type":"null"}]});
        }
    }
    v["required"] = json!(names);
    v["additionalProperties"] = json!(false);
    Ok(())
}
fn strict_schema(v: &Value) -> Result<Value, String> {
    if !v.is_object() {
        return Err("root schema must have type object".into());
    }
    let mut v = v.clone();
    strict_node(&mut v)?;
    if v["type"] != "object" {
        return Err("root schema must have type object".into());
    }
    Ok(v)
}
fn grammar(tool: &Value, support: bool) -> Result<Option<(String, String, String)>, String> {
    if !support || tool["constrainedSampling"]["type"] != "grammar" {
        return Ok(None);
    }
    let config = &tool["constrainedSampling"];
    let l = s(&config["variants"]["openai_lark"]);
    let r = s(&config["variants"]["openai_regex"]);
    let (syntax, definition) = if !l.trim().is_empty() {
        ("lark", l)
    } else if !r.trim().is_empty() {
        ("regex", r)
    } else {
        return Err(format!(
            "Tool \"{}\" cannot use grammar constrained sampling: no supported grammar variant was provided.",
            s(&tool["name"])
        ));
    };
    let schema = &tool["parameters"];
    let failure = if schema["type"] != "object" {
        Some("grammar constrained sampling requires an object parameter schema".into())
    } else if a(&schema["required"]).len() != 1 || !schema["required"][0].is_string() {
        Some("grammar constrained sampling requires exactly one required string property".into())
    } else {
        let p = s(&schema["required"][0]);
        if schema["properties"].get(p).is_none() {
            Some(format!(
                "grammar constrained sampling requires a properties entry for {p}"
            ))
        } else if schema["properties"][p]["type"] != "string" {
            Some(format!(
                "grammar constrained sampling property {p} must have type string"
            ))
        } else {
            None
        }
    };
    if let Some(e) = failure {
        return Err(format!(
            "Tool \"{}\" cannot use grammar constrained sampling: {e}.",
            s(&tool["name"])
        ));
    }
    Ok(Some((
        syntax.into(),
        definition.into(),
        s(&schema["required"][0]).into(),
    )))
}
fn tools_convert(tools: &[Value], o: &Value) -> Result<Vec<Value>, String> {
    let mut result = Vec::new();
    for tool in tools {
        let mut v;
        if let Some((syntax, definition, _)) =
            grammar(tool, flag(o, "supportsOpenAIGrammarTools", false))?
        {
            v = json!({"type":"custom","name":tool["name"],"description":tool["description"],"format":{"type":"grammar","syntax":syntax,"definition":definition}});
        } else {
            let support = flag(o, "supportsStrictMode", true);
            let mut strict = o.get("strict").cloned().unwrap_or(json!(false));
            if tool["constrainedSampling"]["type"] == "json_schema" {
                if support {
                    match strict_schema(&tool["parameters"]) {
                        Ok(_) => strict = json!(true),
                        Err(e) if tool["constrainedSampling"]["strict"] == "require" => {
                            return Err(format!(
                                "Tool \"{}\" requires JSON-schema constrained sampling, but {e}.",
                                s(&tool["name"])
                            ));
                        }
                        Err(_) => {}
                    }
                } else if tool["constrainedSampling"]["strict"] == "require" {
                    return Err(format!(
                        "Tool \"{}\" requires JSON-schema constrained sampling, but strict tools are unsupported.",
                        s(&tool["name"])
                    ));
                }
            }
            let params = if strict == true {
                strict_schema(&tool["parameters"])?
            } else {
                tool["parameters"].clone()
            };
            v = json!({"type":"function","name":tool["name"],"description":tool["description"],"parameters":params});
            if support {
                v["strict"] = strict;
            }
        }
        if flag(o, "toolSearchResult", false) {
            v["defer_loading"] = json!(true);
        }
        result.push(v);
    }
    Ok(result)
}
fn image(v: &Value) -> Value {
    json!({"type":"input_image","detail":"auto","image_url":format!("data:{};base64,{}",s(&v["mimeType"]),s(&v["data"]))})
}
fn messages_convert(
    model: &Value,
    context: &Value,
    allowed: &[Value],
    o: &Value,
    now: &Value,
) -> Result<Vec<Value>, ConversionError> {
    let original = resolve_messages(context, flag(o, "supportsMidConvoSystemMessages", false));
    let anchor = additions_anchor(
        &original,
        flag(o, "supportsAdditionalTools", false) || flag(o, "supportsToolSearch", false),
    );
    let transformed = transform(original, model, allowed, now);
    let mut result = Vec::new();
    let mut index = 0;
    let role =
        if truth(&model["reasoning"]) && flag(&model["compat"], "supportsDeveloperRole", true) {
            "developer"
        } else {
            "system"
        };
    for (source, m) in transformed.iter().enumerate() {
        let leading = source == 0 && m["role"] == "system";
        match s(&m["role"]) {
            "system" => {
                if !leading && anchor && !a(&m["toolsAdded"]).is_empty() {
                    let tools = a(&m["toolsAdded"]);
                    if flag(o, "supportsAdditionalTools", false) {
                        result.push(json!({"type":"additional_tools","role":"developer","tools":tools_convert(tools,&o["toolOptions"])?}));
                    } else if flag(o, "supportsToolSearch", false) {
                        let names = tools.iter().map(|t| s(&t["name"])).collect::<Vec<_>>();
                        let id = format!(
                            "pi_tool_load_{}",
                            short_hash(&format!("system:{index}:{}", names.join(",")))
                        );
                        result.push(json!({"type":"tool_search_call","call_id":id,"execution":"client","status":"completed","arguments":{"query":names.join(" "),"limit":names.len()}}));
                        let opts = overlay(
                            overlay(json!({}), &o["toolOptions"]),
                            &json!({"toolSearchResult":true}),
                        );
                        result.push(json!({"type":"tool_search_output","call_id":id,"execution":"client","status":"completed","tools":tools_convert(tools,&opts)?}));
                    }
                }
                if !leading || flag(o, "includeSystemPrompt", true) {
                    let text = system_text(m, !leading);
                    if !text.is_empty() {
                        result.push(json!({"role":role,"content":text.sanitized()}));
                    }
                }
            }
            "user" => {
                let content = if m["content"].is_string() {
                    vec![json!({"type":"input_text","text":sanitized(&m["content"])})]
                } else {
                    a(&m["content"])
                        .iter()
                        .map(|b| {
                            if b["type"] == "text" {
                                json!({"type":"input_text","text":sanitized(&b["text"])})
                            } else {
                                image(b)
                            }
                        })
                        .collect()
                };
                if !content.is_empty() {
                    result.push(json!({"role":"user","content":content}));
                }
            }
            "assistant" => {
                let same = m["provider"] == model["provider"]
                    && m["api"] == model["api"]
                    && m["model"] == model["id"];
                let different = m["provider"] == model["provider"]
                    && m["api"] == model["api"]
                    && m["model"] != model["id"];
                let mut text_index = 0;
                for b in a(&m["content"]) {
                    match s(&b["type"]) {
                        "thinking" => {
                            if truth(&b["thinkingSignature"]) {
                                let item: Value = crate::js_json::parse(s(&b["thinkingSignature"]))
                                    .map_err(|e| ConversionError {
                                        name: "SyntaxError",
                                        message: e.message,
                                    })?;
                                result.push(item);
                            }
                        }
                        "text" => {
                            let signature = j(&b["textSignature"]);
                            let parsed = if signature.as_str().is_some_and(|s| s.starts_with('{')) {
                                crate::js_json::parse(signature.as_str().unwrap())
                                    .ok()
                                    .filter(|v| v["v"] == 1 && v["id"].is_string())
                            } else {
                                None
                            };
                            let mut id = parsed.as_ref().map(|v| j(&v["id"])).unwrap_or(signature);
                            if id.is_empty() {
                                id = if text_index == 0 {
                                    format!("msg_pi_{index}").into()
                                } else {
                                    format!("msg_pi_{index}_{text_index}").into()
                                };
                            } else if id.len() > 64 {
                                id = format!("msg_{}", short_hash_js(&id)).into();
                            }
                            text_index += 1;
                            let mut v = json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":sanitized(&b["text"]),"annotations":[]}],"status":"completed","id":id});
                            if let Some(p) = parsed
                                .as_ref()
                                .and_then(|v| v.get("phase"))
                                .filter(|v| *v == "commentary" || *v == "final_answer")
                            {
                                v["phase"] = p.clone();
                            }
                            result.push(v);
                        }
                        "toolCall" => {
                            let mut parts = s(&b["id"]).split('|');
                            let call = parts.next().unwrap_or("");
                            let item = parts.next();
                            let prop = o["grammarToolInputProperties"]
                                .get(s(&b["name"]))
                                .and_then(Value::as_str);
                            let mut v = if let Some(p) = prop {
                                let Some(input) = b["arguments"][p].as_js_string() else {
                                    return Err(format!(
                                        "Grammar tool call \"{}\" requires argument \"{p}\" to be a string.",
                                        s(&b["name"])
                                    ).into());
                                };
                                json!({"type":"custom_tool_call","call_id":call,"name":b["name"],"input":input.sanitized()})
                            } else {
                                json!({"type":"function_call","call_id":call,"name":b["name"],"arguments":js_stringify(&b["arguments"])})
                            };
                            if !different
                                && let Some(id) = item.filter(|id| {
                                    id.starts_with(if prop.is_some() { "ctc_" } else { "fc_" })
                                })
                            {
                                v["id"] = json!(id);
                            }
                            if same && let Some(ns) = b.get("namespace") {
                                v["namespace"] = ns.clone();
                            }
                            result.push(v);
                        }
                        _ => {}
                    }
                }
            }
            "toolResult" => {
                let content = a(&m["content"]);
                let text = js_join(
                    &content
                        .iter()
                        .filter(|b| b["type"] == "text")
                        .map(|b| j(&b["text"]))
                        .collect::<Vec<_>>(),
                    "\n",
                );
                let images: Vec<_> = content.iter().filter(|b| b["type"] == "image").collect();
                let output = if images.is_empty() || !supports_image(model) {
                    json!(if !text.is_empty() {
                        text.sanitized()
                    } else if !images.is_empty() {
                        "(see attached image)".into()
                    } else {
                        "(no tool output)".into()
                    })
                } else {
                    let mut v = Vec::new();
                    if !text.is_empty() {
                        v.push(json!({"type":"input_text","text":text.sanitized()}));
                    }
                    v.extend(images.into_iter().map(image));
                    json!(v)
                };
                result.push(json!({"type":if o["grammarToolInputProperties"].get(s(&m["toolName"])).is_some(){"custom_tool_call_output"}else{"function_call_output"},"call_id":s(&m["toolCallId"]).split('|').next().unwrap_or(""),"output":output}));
            }
            _ => {}
        }
        if !leading {
            index += 1;
        }
    }
    Ok(result)
}
fn compat(model: &Value) -> Value {
    overlay(
        json!({"supportsDeveloperRole":true,"supportsMidConvoSystemMessages":false,"sessionAffinityFormat":if model["provider"]=="openrouter"||s(&model["baseUrl"]).contains("openrouter.ai"){"openrouter"}else{"openai"},"supportsLongCacheRetention":true,"supportsStrictMode":false,"supportsOpenAIGrammarTools":false,"supportsAdditionalTools":false,"supportsToolSearch":false,"supportsExplicitPromptCacheMode":false,"supportsMaxOutputTokens":true}),
        &model["compat"],
    )
}
fn cache_retention(o: &Value) -> &str {
    if truth(&o["cacheRetention"]) {
        s(&o["cacheRetention"])
    } else if o["env"]["PI_CACHE_RETENTION"] == "long" {
        "long"
    } else {
        "short"
    }
}
fn clamp_thinking(model: &Value, requested: &str) -> String {
    let levels = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];
    let available = levels
        .iter()
        .filter(|l| {
            if !truth(&model["reasoning"]) {
                **l == "off"
            } else {
                !model["thinkingLevelMap"]
                    .get(**l)
                    .is_some_and(Value::is_null)
                    && ((**l != "max" && **l != "xhigh")
                        || model["thinkingLevelMap"].get(**l).is_some())
            }
        })
        .copied()
        .collect::<Vec<_>>();
    if available.contains(&requested) {
        return requested.into();
    }
    let Some(i) = levels.iter().position(|x| *x == requested) else {
        return available.first().unwrap_or(&"off").to_string();
    };
    for l in levels[i..].iter().chain(levels[..i].iter().rev()) {
        if available.contains(l) {
            return l.to_string();
        }
    }
    available.first().unwrap_or(&"off").to_string()
}
fn sampling(model: &Value, effort: &str, o: &Value) -> Value {
    let clamped = clamp_thinking(model, effort);
    overlay(
        overlay(
            overlay(json!({}), &model["samplingParams"]),
            &model["samplingParamsByThinkingLevel"][&clamped],
        ),
        &o["samplingParams"],
    )
}
fn build_request(
    model: &Value,
    context: &Value,
    o: &Value,
    now: &Value,
) -> Result<(Value, Value), String> {
    let c = compat(model);
    let normalized = resolve_messages(context, flag(&c, "supportsMidConvoSystemMessages", false));
    let mut declared = Vec::new();
    for m in normalized.iter().filter(|m| m["role"] == "system") {
        for t in a(&m["toolsAdded"]) {
            set_named(&mut declared, t);
        }
    }
    let mut grammar_props = Map::new();
    for t in &declared {
        if let Some((_, _, p)) = grammar(t, flag(&c, "supportsOpenAIGrammarTools", false))? {
            grammar_props.insert(s(&t["name"]), json!(p));
        }
    }
    let tool_opts = json!({"supportsStrictMode":c["supportsStrictMode"],"supportsOpenAIGrammarTools":c["supportsOpenAIGrammarTools"]});
    let convert_opts = json!({"grammarToolInputProperties":grammar_props,"supportsMidConvoSystemMessages":c["supportsMidConvoSystemMessages"],"supportsAdditionalTools":c["supportsAdditionalTools"],"supportsToolSearch":c["supportsToolSearch"],"toolOptions":tool_opts});
    let input = messages_convert(
        model,
        &json!({"messages":normalized}),
        a(&json!(["openai", "openai-codex", "opencode"])),
        &convert_opts,
        now,
    )?;
    let retention = cache_retention(o);
    let siwc = model["provider"] == "openai"
        && model["baseUrl"] == "https://api.openai.com/v1"
        && o.get("apiKey").is_some()
        && !s(&o["apiKey"]).starts_with("sk-");
    let mut params = json!({"model":model["id"],"input":input,"stream":true,"store":false});
    if retention != "none"
        && let Some(id) = o.get("sessionId")
    {
        params["prompt_cache_key"] = json!(s(id).chars().take(64).collect::<String>());
    }
    if !siwc {
        if retention == "long"
            && flag(&c, "supportsLongCacheRetention", true)
            && !flag(&c, "supportsExplicitPromptCacheMode", false)
        {
            params["prompt_cache_retention"] = json!("24h");
        }
        if flag(&c, "supportsExplicitPromptCacheMode", false) {
            if retention == "none" {
                params["prompt_cache_options"] = json!({"mode":"explicit"});
            } else if retention == "long" && flag(&c, "supportsLongCacheRetention", true) {
                params["prompt_cache_options"] = json!({"ttl":"30m"});
            }
        }
        if truth(&o["maxTokens"]) && flag(&c, "supportsMaxOutputTokens", true) {
            params["max_output_tokens"] = number(n(&o["maxTokens"]).max(16.0));
        }
        if let Some(v) = o.get("temperature") {
            params["temperature"] = v.clone();
        }
    }
    if let Some(v) = o.get("serviceTier") {
        params["service_tier"] = v.clone();
    }
    let tools = if additions_anchor(
        &normalized,
        flag(&c, "supportsAdditionalTools", false) || flag(&c, "supportsToolSearch", false),
    ) {
        normalized
            .first()
            .filter(|m| m["role"] == "system")
            .map(|m| a(&m["toolsAdded"]).to_vec())
            .unwrap_or_default()
    } else {
        current_tools(&normalized)
    };
    if !tools.is_empty() {
        params["tools"] = json!(tools_convert(&tools, &tool_opts)?);
    }
    if let Some(v) = o.get("toolChoice") {
        params["tool_choice"] = v.clone();
    }
    let effort = if let Some(e) = o.get("reasoningEffort").filter(|v| !v.is_null()) {
        s(e)
    } else if truth(&o["reasoningSummary"]) {
        "medium"
    } else {
        ""
    };
    if truth(&model["reasoning"]) {
        if !effort.is_empty() {
            let mapped = model["thinkingLevelMap"]
                .get(effort)
                .filter(|v| !v.is_null())
                .cloned()
                .unwrap_or(json!(effort));
            params["reasoning"] = json!({"effort":mapped,"summary":if truth(&o["reasoningSummary"]){o["reasoningSummary"].clone()}else{json!("auto")}});
            params["include"] = json!(["reasoning.encrypted_content"]);
        } else if model["provider"] != "github-copilot"
            && !model["thinkingLevelMap"]
                .get("off")
                .is_some_and(Value::is_null)
        {
            params["reasoning"] = json!({"effort":model["thinkingLevelMap"].get("off").cloned().unwrap_or(json!("none"))});
        }
        if model["provider"] == "xai" {
            params["include"] = json!(["reasoning.encrypted_content"]);
        }
    }
    params = overlay(
        params,
        &sampling(model, if effort.is_empty() { "off" } else { effort }, o),
    );
    Ok((params, json!(grammar_props)))
}
fn request_headers(model: &Value, o: &Value) -> Result<Value, String> {
    let key = s(&o["apiKey"]);
    let has_auth = o["headers"].as_object().is_some_and(|m| {
        m.iter().any(|(k, v)| {
            (k.eq_ignore_ascii_case("authorization")
                || k.eq_ignore_ascii_case("cf-aig-authorization"))
                && !s(v).trim().is_empty()
        })
    });
    let key = if !key.is_empty() {
        key
    } else if has_auth {
        "unused"
    } else {
        return Err(format!(
            "No API key for provider: {}",
            s(&model["provider"])
        ));
    };
    let mut h = json!({"authorization":format!("Bearer {key}")});
    let mut merged = overlay(json!({}), &model["headers"]);
    if cache_retention(o) != "none" && truth(&o["sessionId"]) {
        let session = o["sessionId"].clone();
        let c = compat(model);
        if c["sessionAffinityFormat"] == "openrouter" {
            merged["x-session-id"] = session;
        } else {
            if c["sessionAffinityFormat"] == "openai" {
                merged["session_id"] = session.clone();
            }
            merged["x-client-request-id"] = session;
        }
    }
    merged = overlay(merged, &o["headers"]);
    if let Some(m) = merged.as_object() {
        for (k, v) in m {
            let k = k.to_lowercase();
            if v.is_null() {
                h.as_object_mut().unwrap().remove(&k);
            } else {
                h[&k] = json!(s(v).trim());
            }
        }
    }
    Ok(h)
}
fn http_failure(model: &Value, status: u64, body: &Value) -> String {
    let data = body.get("error").unwrap_or(&Value::Null);
    let message = if truth(&data["message"]) {
        if data["message"].is_string() {
            s(&data["message"]).to_string()
        } else {
            js_stringify(&data["message"])
        }
    } else if truth(data) {
        js_stringify(data)
    } else {
        js_stringify(body)
    };
    let sdk = format!("{status} {message}");
    let body_text = if data.is_object() && !data.as_object().unwrap().is_empty() {
        Some(js_stringify(data))
    } else {
        None
    };
    let reason = body_text.filter(|text| !sdk.contains(text)).unwrap_or(sdk);
    let prefix = if model["provider"] == "openai" {
        "OpenAI"
    } else {
        s(&model["provider"])
    };
    format!("{prefix} API error ({status}): {reason}")
}
fn utf16_len(text: &str) -> f64 {
    text.encode_utf16().count() as f64
}
fn estimate_message(m: &Value) -> f64 {
    if m["role"] == "system" {
        return (system_text(m, false).len() as f64 / 3.5).ceil()
            + ["toolsAdded", "toolsRemoved"]
                .iter()
                .map(|k| {
                    if a(&m[*k]).is_empty() {
                        0.0
                    } else {
                        (utf16_len(&js_stringify(&m[*k])) / 3.5).ceil()
                    }
                })
                .sum::<f64>();
    }
    let chars = if m["content"].is_string() {
        utf16_len(s(&m["content"]))
    } else if m["role"] == "user" || m["role"] == "toolResult" {
        a(&m["content"])
            .iter()
            .map(|b| {
                if b["type"] == "text" {
                    utf16_len(s(&b["text"]))
                } else {
                    4800.0
                }
            })
            .sum()
    } else {
        a(&m["content"])
            .iter()
            .map(|b| match s(&b["type"]) {
                "text" => utf16_len(s(&b["text"])),
                "thinking" => utf16_len(s(&b["thinking"])),
                _ => utf16_len(s(&b["name"])) + utf16_len(&js_stringify(&b["arguments"])),
            })
            .sum()
    };
    (chars / 3.5).ceil()
}
fn estimate_context(context: &Value) -> f64 {
    let messages = a(&context["messages"]);
    let mut latest = f64::NEG_INFINITY;
    let mut usage = None;
    for (index, m) in messages.iter().enumerate() {
        let u = &m["usage"];
        let count = if truth(&u["totalTokens"]) {
            n(&u["totalTokens"])
        } else {
            n(&u["input"]) + n(&u["output"]) + n(&u["cacheRead"]) + n(&u["cacheWrite"])
        };
        if m["role"] == "assistant"
            && n(&m["timestamp"]) >= latest
            && m["stopReason"] != "error"
            && m["stopReason"] != "aborted"
            && count > 0.0
        {
            usage = Some((index, count));
        }
        latest = latest.max(n(&m["timestamp"]));
    }
    if let Some((i, count)) = usage {
        count + messages[i + 1..].iter().map(estimate_message).sum::<f64>()
    } else {
        messages.iter().map(estimate_message).sum()
    }
}
fn simple_options(model: &Value, context: &Value, o: &Value) -> Value {
    let mut next = o.clone();
    let requested = o
        .get("maxTokens")
        .filter(|v| !v.is_null())
        .map(n)
        .unwrap_or(n(&model["maxTokens"]));
    let cap = if n(&model["contextWindow"]) <= 0.0 {
        requested.max(1.0)
    } else {
        requested.min((n(&model["contextWindow"]) - estimate_context(context) - 4096.0).max(1.0))
    };
    next["maxTokens"] = number(cap);
    next["samplingParams"] = sampling(
        model,
        if truth(&o["reasoning"]) {
            s(&o["reasoning"])
        } else {
            "off"
        },
        o,
    );
    next.as_object_mut().unwrap().remove("reasoningEffort");
    next.as_object_mut().unwrap().remove("reasoningSummary");
    if truth(&o["reasoning"]) {
        let level = clamp_thinking(model, s(&o["reasoning"]));
        if level != "off" {
            next["reasoningEffort"] = json!(level);
        }
    }
    next
}

/// Explicit protocol inputs supplied by an application; no account or model defaults.
pub struct RequestInput<'a> {
    pub model: &'a Value,
    pub context: &'a Value,
    pub options: &'a Value,
    pub now_ms: f64,
    pub use_simple: bool,
}

/// Protocol callbacks run in the source order. They own neither tools nor history.
pub trait ResponseHooks: Send {
    fn on_payload(&mut self, _payload: &Value, _model: &Value) -> Result<Option<Value>, String> {
        Ok(None)
    }
    fn on_response(
        &mut self,
        _status: u16,
        _headers: &Value,
        _model: &Value,
    ) -> Result<(), String> {
        Ok(())
    }
    fn on_provider_event(&mut self, _event: &Value, _model: &Value) -> Result<(), String> {
        Ok(())
    }
    fn on_emit(&mut self, _event: &Value) {}
}
pub struct NoopHooks;
impl ResponseHooks for NoopHooks {}

impl std::fmt::Display for ConversionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ConversionError {}

pub fn convert_messages(
    model: &Value,
    context: &Value,
    allowed_providers: &[Value],
    options: &Value,
    now_ms: f64,
) -> Result<Vec<Value>, ConversionError> {
    messages_convert(model, context, allowed_providers, options, &json!(now_ms))
}
pub fn convert_tools(tools: &[Value], options: &Value) -> Result<Vec<Value>, String> {
    tools_convert(tools, options)
}
pub fn initial_response(model: &Value, now_ms: f64) -> Value {
    fresh(model, &json!(now_ms))
}
pub struct ReductionResult {
    pub result: Value,
    pub events: Vec<Value>,
    pub error: Option<String>,
}
pub fn reduce_response(
    model: &Value,
    options: &Value,
    initial: &Value,
    events: &[Value],
) -> ReductionResult {
    let mut reducer = Reducer {
        output: initial.clone(),
        events: Vec::new(),
        slots: HashMap::new(),
        reasoning: HashMap::new(),
        terminal: false,
        model: model.clone(),
        options: options.clone(),
        tier: false,
        hooks: Box::new(NoopHooks),
    };
    let error = reducer.process(events).err();
    ReductionResult {
        result: reducer.output,
        events: reducer.events,
        error,
    }
}

#[derive(Clone, Debug)]
pub struct RequestPlan {
    pub url: String,
    pub headers: Value,
    pub body: Value,
}
pub struct ResponseSession {
    reducer: Reducer,
}
impl ResponseSession {
    pub fn new(model: &Value, options: &Value, now_ms: f64, hooks: Box<dyn ResponseHooks>) -> Self {
        Self {
            reducer: Reducer {
                output: initial_response(model, now_ms),
                events: Vec::new(),
                slots: HashMap::new(),
                reasoning: HashMap::new(),
                terminal: false,
                model: model.clone(),
                options: options.clone(),
                tier: true,
                hooks,
            },
        }
    }
    pub fn accept_headers(&mut self, status: u16, headers: Value) -> Result<(), String> {
        self.reducer
            .hooks
            .on_response(status, &headers, &self.reducer.model)?;
        self.reducer.push(json!({"type":"start"}));
        Ok(())
    }
    pub fn feed(&mut self, event: &Value) -> Result<(), String> {
        self.reducer
            .process_slice(std::slice::from_ref(event), false)
    }
    pub fn finish(&mut self) -> Result<(), String> {
        self.reducer.process_slice(&[], true)?;
        if self.reducer.output["stopReason"] == "pending" {
            return Err("OpenAI Responses stream ended without a stop reason".into());
        }
        if self.reducer.output["stopReason"] == "error"
            || self.reducer.output["stopReason"] == "aborted"
        {
            return Err(if truth(&self.reducer.output["errorMessage"]) {
                s(&self.reducer.output["errorMessage"]).into()
            } else {
                "An unknown error occurred".into()
            });
        }
        self.reducer.emit(json!({"type":"done","reason":self.reducer.output["stopReason"],"message":self.reducer.output}));
        Ok(())
    }
    pub fn finish_aborted(&mut self) -> Result<(), String> {
        self.reducer.process_slice(&[], true)?;
        Err("Request was aborted".into())
    }
    pub fn fail(&mut self, message: &str, aborted: bool) {
        for block in self.reducer.output["content"].as_array_mut().unwrap() {
            if let Some(map) = block.as_object_mut() {
                for key in ["index", "partialJson", "customInput"] {
                    map.remove(key);
                }
            }
        }
        self.reducer.output["stopReason"] = json!(if aborted { "aborted" } else { "error" });
        self.reducer.output["errorMessage"] = json!(if message
            .contains("subscription_sharing_usage_limit_exceeded")
        {
            format!("{message}\nCheck your ChatGPT usage: https://chatgpt.com/settings/usage")
        } else {
            message.into()
        });
        self.reducer.emit(json!({"type":"error","reason":self.reducer.output["stopReason"],"error":self.reducer.output}));
    }
    pub fn result(&self) -> &Value {
        &self.reducer.output
    }
    pub fn events(&self) -> &[Value] {
        &self.reducer.events
    }
    /// A streaming consumer can release snapshots without changing reducer state.
    pub fn take_events(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.reducer.events)
    }
}
pub fn prepare_request(
    input: RequestInput<'_>,
    mut hooks: Box<dyn ResponseHooks>,
) -> Result<(RequestPlan, ResponseSession), String> {
    let mut options = if input.use_simple {
        simple_options(input.model, input.context, input.options)
    } else {
        input.options.clone()
    };
    let headers = request_headers(input.model, &options)?;
    let (mut body, properties) =
        build_request(input.model, input.context, &options, &json!(input.now_ms))?;
    options["grammarToolInputProperties"] = properties;
    if let Some(next) = hooks.on_payload(&body, input.model)? {
        body = next;
    }
    Ok((
        RequestPlan {
            url: format!(
                "{}/responses",
                s(&input.model["baseUrl"]).trim_end_matches('/')
            ),
            headers,
            body,
        },
        ResponseSession::new(input.model, &options, input.now_ms, hooks),
    ))
}
pub fn format_http_failure(model: &Value, status: u64, body: &Value) -> String {
    http_failure(model, status, body)
}
