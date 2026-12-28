// Client for OpenAI-compatible servers: model list and streaming chat.

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    /// None if the server does not report it
    pub context_length: Option<usize>,
    /// Whether the model can look at images. None if the server does not say.
    pub vision: Option<bool>,
}

/// Server root without a trailing slash or `/v1`. Most servers document their
/// base URL as `http://host/v1`, and every path below adds its own prefix.
fn api_root(base_url: &str) -> &str {
    let url = base_url.trim().trim_end_matches('/');
    url.strip_suffix("/v1").unwrap_or(url).trim_end_matches('/')
}

/// Fetch /v1/models from an OpenAI-compatible server.
/// For OpenRouter-style servers we also try /api/v1/models for context_length.
pub async fn fetch_models(base_url: &str, api_key: &str) -> Result<Vec<ModelInfo>, String> {
    let client = reqwest::Client::new();
    let get = |url: &str| {
        let req = client.get(url);
        if api_key.is_empty() { req } else { req.bearer_auth(api_key) }
    };

    let url = format!("{}/v1/models", api_root(base_url));
    let resp = get(&url).send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    let body: Value = resp.json().await.map_err(|e| e.to_string())?;

    if !status.is_success() {
        return Err(format!("HTTP {}: {}", status.as_u16(), raw_body(&body)));
    }
    // Some servers answer unknown paths with 200 and an error body. `data` may be
    // null when no models are installed, so only a missing key is an error.
    if body.get("data").is_none() {
        return Err(format!("{url} did not return a model list: {}", raw_body(&body)));
    }

    let mut models: Vec<ModelInfo> = Vec::new();
    if let Some(data) = body.get("data").and_then(|d| d.as_array()) {
        for m in data {
            if let Some(id) = m.get("id").and_then(|i| i.as_str()) {
                models.push(ModelInfo { id: id.to_string(), context_length: None, vision: vision(m) });
            }
        }
    }

    // OpenRouter lists context_length per model here.
    if base_url.contains("openrouter") || body.get("data").is_some() {
        let or_url = format!("{}/api/v1/models", api_root(base_url));
        if let Ok(or_resp) = get(&or_url).send().await {
            if let Ok(or_body) = or_resp.json::<Value>().await {
                if let Some(data) = or_body.get("data").and_then(|d| d.as_array()) {
                    for m in data {
                        let id = m.get("id").and_then(|i| i.as_str()).unwrap_or("");
                        let ctx = m.get("context_length").and_then(|c| c.as_u64());
                        if let Some(entry) = models.iter_mut().find(|e| e.id == id) {
                            entry.context_length = ctx.map(|c| c as usize);
                        } else if !id.is_empty() {
                            models.push(ModelInfo { id: id.to_string(), context_length: ctx.map(|c| c as usize), vision: vision(m) });
                        }
                    }
                }
            }
        }
    }

    // Some servers include the context size in /v1/models.
    for m in &body_data(&body) {
        let id = m.get("id").and_then(|i| i.as_str()).unwrap_or("");
        let ctx = m
            .get("max_context_length")
            .or_else(|| m.get("context_length"))
            .or_else(|| m.get("n_ctx"))
            .and_then(|c| c.as_u64())
            .map(|c| c as usize)
            .filter(|c| *c > 0);
        if let Some(entry) = models.iter_mut().find(|e| e.id == id) {
            if entry.context_length.is_none() {
                entry.context_length = ctx;
            }
        }
    }

    let lms_url = format!("{}/api/v0/models", api_root(base_url));
    if let Ok(lms_resp) = get(&lms_url).send().await {
        if let Ok(lms_body) = lms_resp.json::<Value>().await {
            if let Some(data) = lms_body.get("data").and_then(|d| d.as_array()) {
                for m in data {
                    let id = m.get("id").and_then(|i| i.as_str()).unwrap_or("");
                    if let Some(entry) = models.iter_mut().find(|e| e.id == id) {
                        if entry.context_length.is_none() {
                            entry.context_length = lm_studio_context(m);
                        }
                        entry.vision = entry.vision.or(vision(m));
                    }
                }
            }
        }
    }

    Ok(models)
}

/// LM Studio marks vision models with a type, OpenRouter lists what they accept.
fn vision(model: &Value) -> Option<bool> {
    match model["type"].as_str() {
        Some("vlm") => return Some(true),
        Some("llm") => return Some(false),
        _ => {}
    }
    let inputs = model["architecture"]["input_modalities"].as_array()?;
    Some(inputs.iter().any(|i| i == "image"))
}

/// Context size from LM Studio's /api/v0/models. A loaded model can be running with
/// a smaller window than its maximum.
fn lm_studio_context(model: &Value) -> Option<usize> {
    ["loaded_context_length", "max_context_length"]
        .iter()
        .find_map(|field| model.get(field)?.as_u64().filter(|n| *n > 0))
        .map(|n| n as usize)
}

fn body_data(body: &Value) -> Vec<Value> {
    body.get("data").and_then(|d| d.as_array()).cloned().unwrap_or_default()
}

/// Returns the number of models.
pub async fn test_connection(base_url: &str, api_key: &str) -> Result<usize, String> {
    let models = fetch_models(base_url, api_key).await?;
    Ok(models.len())
}

pub enum ChatEvent {
    /// The next part of the reply.
    Text(String),
    /// The model is reasoning or preparing a tool call, which isn't part of the reply.
    Thinking,
}

#[derive(Debug, Default, PartialEq)]
pub struct ReplyStats {
    /// As counted by the server, reasoning included. None if it doesn't say.
    pub tokens: Option<i64>,
    pub tokens_per_sec: Option<f64>,
}

#[derive(Debug, Default, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// JSON, as written by the model.
    pub arguments: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct Reply {
    pub stats: ReplyStats,
    pub tool_calls: Vec<ToolCall>,
}

/// Request fields that some servers reject and that a chat works without.
const OPTIONAL_PARAMS: [&str; 2] = ["temperature", "stream_options"];

/// Stream a chat completion, calling `on_event` as the reply comes in. Optional
/// parameters the server rejects are dropped and the request is sent again.
pub async fn chat_stream(
    base_url: &str,
    api_key: &str,
    model: &str,
    messages: &[Value],
    temperature: f64,
    tools: Option<&Value>,
    on_event: &mut (dyn FnMut(ChatEvent) + Send),
) -> Result<Reply, String> {
    let client = reqwest::Client::new();
    let url = format!("{}/v1/chat/completions", api_root(base_url));

    let mut payload = json!({
        "model": model,
        "messages": messages,
        "temperature": temperature,
        "stream": true,
        "stream_options": { "include_usage": true },
    });
    if let Some(t) = tools {
        payload["tools"] = t.clone();
    }

    loop {
        let mut req = client.post(&url).json(&payload);
        if !api_key.is_empty() {
            req = req.bearer_auth(api_key);
        }
        let resp = req.send().await.map_err(|e| e.to_string())?;
        let status = resp.status();
        if status.is_success() {
            return stream_sse(resp, on_event).await;
        }
        let raw = resp.text().await.unwrap_or_default();
        if !(matches!(status.as_u16(), 400 | 422) && drop_rejected_params(&mut payload, &raw)) {
            return Err(format!("HTTP {}: {}", status.as_u16(), raw));
        }
    }
}

/// Remove the optional parameters an error message complains about, or all of
/// them if it doesn't name one. Returns whether anything was removed.
fn drop_rejected_params(payload: &mut Value, error: &str) -> bool {
    let error = error.to_lowercase();
    let mut rejected: Vec<&str> = OPTIONAL_PARAMS.into_iter().filter(|p| error.contains(p)).collect();
    if rejected.is_empty() && ["unsupported parameter", "unknown parameter"].iter().any(|t| error.contains(t)) {
        rejected = OPTIONAL_PARAMS.to_vec();
    }
    let Some(fields) = payload.as_object_mut() else { return false };
    let before = fields.len();
    fields.retain(|name, _| !rejected.contains(&name.as_str()));
    fields.len() < before
}

async fn stream_sse(
    resp: reqwest::Response,
    on_event: &mut (dyn FnMut(ChatEvent) + Send),
) -> Result<Reply, String> {
    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    let mut stats = ReplyStats::default();
    let mut tool_calls = Vec::new();
    let mut pieces = 0;
    let mut first = None;
    let mut last = Instant::now();

    'reply: while let Some(chunk) = stream.next().await {
        buf.extend_from_slice(&chunk.map_err(|e| e.to_string())?);

        // Only decode whole lines: a chunk can end in the middle of a character.
        while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            let Some(data) = line.trim().strip_prefix("data:").map(str::trim) else { continue };
            if data == "[DONE]" {
                break 'reply;
            }
            let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
            if v.get("error").is_some_and(|e| !e.is_null()) {
                return Err(raw_body(&v));
            }

            if let Some(n) = v["usage"]["completion_tokens"].as_i64() {
                stats.tokens = Some(n);
            }
            // LM Studio and llama.cpp can report the speed themselves.
            let reported = v["stats"]["tokens_per_second"].as_f64().or(v["timings"]["predicted_per_second"].as_f64());
            stats.tokens_per_sec = reported.or(stats.tokens_per_sec);

            let delta = &v["choices"][0]["delta"];
            let has_text = |field: &str| delta[field].as_str().is_some_and(|t| !t.is_empty());
            let calls = delta["tool_calls"].as_array().filter(|c| !c.is_empty());
            let event = if has_text("content") {
                ChatEvent::Text(delta["content"].as_str().unwrap_or_default().to_string())
            } else if has_text("reasoning_content") || has_text("reasoning") || calls.is_some() {
                ChatEvent::Thinking
            } else {
                continue;
            };
            for call in calls.into_iter().flatten() {
                add_tool_call(&mut tool_calls, call);
            }
            pieces += 1;
            last = Instant::now();
            first.get_or_insert(last);
            on_event(event);
        }
    }

    let Some(first) = first else {
        return Err("the server sent an empty reply".into());
    };
    if stats.tokens_per_sec.is_none() {
        // Without a token count, assume one token per piece, as most servers send.
        stats.tokens_per_sec = speed(stats.tokens.unwrap_or(pieces), last - first);
    }
    Ok(Reply { stats, tool_calls })
}

/// Tool calls arrive in fragments: the id and name first, then the arguments a
/// few characters at a time. A new id starts a new call.
fn add_tool_call(calls: &mut Vec<ToolCall>, part: &Value) {
    let id = part["id"].as_str().unwrap_or_default();
    let index = part["index"].as_u64().map(|i| i as usize);
    let known = match index {
        Some(i) if i < calls.len() => id.is_empty() || calls[i].id == id,
        Some(_) => false,
        None => id.is_empty() && !calls.is_empty(),
    };
    if !known {
        let id = if id.is_empty() { format!("call_{}", calls.len()) } else { id.to_string() };
        calls.push(ToolCall { id, ..Default::default() });
    }
    let at = index.filter(|_| known).unwrap_or(calls.len() - 1);
    let call = &mut calls[at];
    call.name.push_str(part["function"]["name"].as_str().unwrap_or_default());
    match &part["function"]["arguments"] {
        Value::String(text) => call.arguments.push_str(text),
        Value::Null => {}
        object => call.arguments = object.to_string(),
    }
}

/// Tokens per second. The clock starts when the first token arrives, so that one
/// doesn't count. None if the reply is too short to measure.
fn speed(tokens: i64, elapsed: Duration) -> Option<f64> {
    (tokens > 1 && elapsed >= Duration::from_millis(50)).then(|| (tokens - 1) as f64 / elapsed.as_secs_f64())
}

fn raw_body(v: &Value) -> String {
    v.get("error")
        .and_then(|e| e.get("message").unwrap_or(e).as_str())
        .unwrap_or("unknown error")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_root_accepts_urls_with_and_without_v1() {
        for url in ["http://localhost:1234", "http://localhost:1234/", "http://localhost:1234/v1", " http://localhost:1234/v1/ "] {
            assert_eq!(api_root(url), "http://localhost:1234");
        }
        assert_eq!(api_root("https://openrouter.ai/api/v1"), "https://openrouter.ai/api");
    }

    #[test]
    fn lm_studio_context_prefers_loaded_size() {
        assert_eq!(lm_studio_context(&json!({ "max_context_length": 32768 })), Some(32768));
        assert_eq!(lm_studio_context(&json!({ "max_context_length": 32768, "loaded_context_length": 4096 })), Some(4096));
        assert_eq!(lm_studio_context(&json!({ "id": "x" })), None);
    }

    #[test]
    fn drops_only_the_rejected_parameter() {
        let full = json!({ "model": "m", "temperature": 0.7, "stream_options": {} });

        let mut p = full.clone();
        assert!(drop_rejected_params(&mut p, "Unknown field: stream_options"));
        assert_eq!(p, json!({ "model": "m", "temperature": 0.7 }));
        assert!(!drop_rejected_params(&mut p, "Unknown field: stream_options"), "must not retry forever");

        let mut p = full.clone();
        assert!(drop_rejected_params(&mut p, "Unsupported parameter"));
        assert_eq!(p, json!({ "model": "m" }));

        let mut p = full.clone();
        assert!(!drop_rejected_params(&mut p, "context length exceeded"));
        assert_eq!(p, full);
    }

    #[test]
    fn speed_ignores_the_first_token() {
        assert_eq!(speed(101, Duration::from_secs(4)), Some(25.0));
        assert_eq!(speed(1, Duration::from_secs(4)), None);
        assert_eq!(speed(100, Duration::ZERO), None);
    }

    /// Serve one response in the given pieces and stream it.
    fn stream(pieces: Vec<Vec<u8>>) -> (Result<Reply, String>, String, usize) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let _ = conn.read(&mut [0; 4096]);
            conn.set_nodelay(true).unwrap();
            conn.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n").unwrap();
            for piece in pieces {
                conn.write_all(&piece).unwrap();
                std::thread::sleep(Duration::from_millis(60));
            }
        });
        let (mut text, mut thinking) = (String::new(), 0);
        let result = tauri::async_runtime::block_on(chat_stream(&url, "", "m", &[], 0.7, None, &mut |e| match e {
            ChatEvent::Text(t) => text.push_str(&t),
            ChatEvent::Thinking => thinking += 1,
        }));
        server.join().unwrap();
        (result, text, thinking)
    }

    fn delta(field: &str, text: &str) -> Vec<u8> {
        let mut delta = serde_json::Map::new();
        delta.insert(field.into(), text.into());
        format!("data: {}\n\n", json!({ "choices": [{ "delta": delta }] })).into_bytes()
    }

    #[test]
    fn streams_reasoning_text_and_usage() {
        let emoji = delta("content", "caf\u{e9} \u{1F600}");
        let cut = emoji.iter().position(|b| *b == 0xC3).unwrap() + 1; // middle of a character
        let (result, text, thinking) = stream(vec![
            delta("reasoning_content", "hmm"),
            emoji[..cut].to_vec(),
            emoji[cut..].to_vec(),
            b"data: {\"choices\":[],\"usage\":{\"completion_tokens\":42}}\n\ndata: [DONE]\n\n".to_vec(),
        ]);
        let stats = result.unwrap().stats;
        assert_eq!((text.as_str(), thinking), ("caf\u{e9} \u{1F600}", 1));
        assert_eq!(stats.tokens, Some(42));
        assert!(stats.tokens_per_sec.is_some_and(|s| s > 0.0));
    }

    #[test]
    fn tool_calls_are_put_together_from_fragments() {
        let mut calls = Vec::new();
        for part in [
            json!({ "index": 0, "id": "a", "function": { "name": "crop_image", "arguments": "" } }),
            json!({ "index": 0, "function": { "arguments": "{\"x\":" } }),
            json!({ "index": 0, "function": { "arguments": "1}" } }),
            json!({ "index": 1, "id": "b", "function": { "name": "flip_image", "arguments": "{}" } }),
            json!({ "index": 0, "id": "c", "function": { "name": "invert_image", "arguments": {} } }), // some servers always say 0
        ] {
            add_tool_call(&mut calls, &part);
        }
        let got: Vec<_> = calls.iter().map(|c| (c.id.as_str(), c.name.as_str(), c.arguments.as_str())).collect();
        assert_eq!(got, [("a", "crop_image", "{\"x\":1}"), ("b", "flip_image", "{}"), ("c", "invert_image", "{}")]);
    }

    #[test]
    fn vision_support() {
        assert_eq!(vision(&json!({ "type": "vlm" })), Some(true));
        assert_eq!(vision(&json!({ "type": "llm" })), Some(false));
        assert_eq!(vision(&json!({ "architecture": { "input_modalities": ["text", "image"] } })), Some(true));
        assert_eq!(vision(&json!({ "id": "x" })), None);
    }

    #[test]
    fn errors_during_the_stream_are_reported() {
        let error = b"event: error\ndata: {\"error\":{\"message\":\"model crashed\"}}\n\n".to_vec();
        assert_eq!(stream(vec![delta("content", "par"), error]).0, Err("model crashed".into()));
        assert_eq!(stream(vec![b"{\"not\":\"a stream\"}".to_vec()]).0, Err("the server sent an empty reply".into()));
    }
}
