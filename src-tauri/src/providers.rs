// Client for OpenAI-compatible servers: model list and streaming chat.

use crate::{prices, responses};
use futures_util::StreamExt;
use reqwest::redirect;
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

/// Services with their own address, by their id in the public price list.
pub const KNOWN_SERVICES: [(&str, &str); 9] = [
    ("openai", OPENAI),
    ("anthropic", "https://api.anthropic.com/v1"),
    ("google", "https://generativelanguage.googleapis.com/v1beta/openai"),
    ("mistral", "https://api.mistral.ai/v1"),
    ("xai", "https://api.x.ai/v1"),
    ("groq", "https://api.groq.com/openai/v1"),
    ("deepseek", "https://api.deepseek.com/v1"),
    ("zai", "https://api.z.ai/api/paas/v4"),
    ("moonshotai", "https://api.moonshot.ai/v1"),
];

const OPENAI: &str = "https://api.openai.com/v1";

fn on_host(base_url: &str, host: &str) -> bool {
    let rest = base_url.trim().split_once("://").map_or(base_url.trim(), |(_, rest)| rest);
    rest.split(['/', ':']).next().is_some_and(|h| h.eq_ignore_ascii_case(host))
}

/// Address for a request. Most servers expect `/v1` in it, which people often leave out.
/// If the address already names a version (`/v4`, `/v1beta/openai`), it is used as it is.
fn endpoint(base_url: &str, path: &str) -> String {
    let url = base_url.trim().trim_end_matches('/');
    let mut folders = url.split_once("://").map_or(url, |(_, rest)| rest).split('/').skip(1);
    let versioned = folders.any(|f| f.strip_prefix('v').is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit())));
    if versioned { format!("{url}/{path}") } else { format!("{url}/v1/{path}") }
}

/// Whether others could read what is sent to an address: it has no encryption and is
/// not in the home network.
pub fn is_exposed(base_url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base_url.trim()) else { return false };
    url.scheme() == "http" && !prices::is_local(url.host_str().unwrap_or_default())
}

/// Follows redirects like any other, but not from an encrypted address to an unencrypted one.
fn client() -> Result<reqwest::Client, String> {
    let policy = redirect::Policy::custom(|next| {
        if next.previous().last().is_some_and(|from| loses_encryption(from, next.url())) {
            next.error("the server wanted to continue without encryption")
        } else {
            redirect::Policy::default().redirect(next)
        }
    });
    reqwest::Client::builder().redirect(policy).build().map_err(|e| e.to_string())
}

fn loses_encryption(from: &reqwest::Url, to: &reqwest::Url) -> bool {
    from.scheme() == "https" && to.scheme() != "https"
}

/// Fetch the model list from an OpenAI-compatible server.
pub async fn fetch_models(base_url: &str, api_key: &str) -> Result<Vec<ModelInfo>, String> {
    let client = client()?;
    let get = |url: &str| {
        let req = client.get(url);
        if api_key.is_empty() { req } else { req.bearer_auth(api_key) }
    };

    let url = endpoint(base_url, "models");
    // Anthropic's model list is not part of its OpenAI-compatible interface.
    let request = match on_host(base_url, "api.anthropic.com") {
        true => client.get(format!("{url}?limit=1000")).header("x-api-key", api_key).header("anthropic-version", "2023-06-01"),
        false => get(&url),
    };
    let resp = request.send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or_default();

    if !status.is_success() {
        return Err(format!("HTTP {}: {}", status.as_u16(), raw_body(&body)));
    }
    // Some servers answer unknown paths with 200 and an error body. `data` may be
    // null when no models are installed, so only a missing key is an error.
    let Some(data) = body.get("data") else {
        return Err(format!("{url} did not return a model list: {}", raw_body(&body)));
    };

    let mut models: Vec<ModelInfo> = Vec::new();
    for m in data.as_array().into_iter().flatten() {
        if let Some(id) = m["id"].as_str() {
            // Some servers include the context size.
            let context = ["max_context_length", "context_length", "context_window", "n_ctx"].iter().find_map(|field| m[field].as_u64());
            models.push(ModelInfo {
                id: id.to_string(),
                context_length: context.filter(|c| *c > 0).map(|c| c as usize),
                vision: vision(m),
            });
        }
    }

    // LM Studio says more about its models here.
    let root = base_url.trim().trim_end_matches('/');
    let root = root.strip_suffix("/v1").unwrap_or(root);
    if root.split_once("://").map_or(root, |(_, rest)| rest).contains('/') {
        return Ok(models);
    }
    if let Ok(lms_resp) = get(&format!("{root}/api/v0/models")).send().await {
        if let Ok(lms_body) = lms_resp.json::<Value>().await {
            for m in lms_body["data"].as_array().into_iter().flatten() {
                if let Some(entry) = models.iter_mut().find(|e| m["id"] == *e.id) {
                    entry.context_length = entry.context_length.or(lm_studio_context(m));
                    entry.vision = entry.vision.or(vision(m));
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

/// Context size from LM Studio's /api/v0/models. A loaded model usually runs with a smaller
/// window than its maximum. How small is only known once it is loaded.
fn lm_studio_context(model: &Value) -> Option<usize> {
    let size = |field: &str| model[field].as_u64().filter(|n| *n > 0).map(|n| n as usize);
    let most = size("max_context_length");
    match model["state"].as_str() {
        Some("not-loaded") => most.map(|n| n.min(32_768)),
        _ => size("loaded_context_length").or(most),
    }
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

/// Tokens to pay for. Estimated if the server doesn't count them.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Usage {
    pub input: i64,
    /// Part of the input that the server still had from an earlier request.
    pub cached: i64,
    /// Reasoning included.
    pub output: i64,
}

impl std::ops::AddAssign for Usage {
    fn add_assign(&mut self, other: Self) {
        self.input += other.input;
        self.cached += other.cached;
        self.output += other.output;
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// JSON, as written by the model.
    pub arguments: String,
    /// Anything else the server added, such as Google's signatures. It wants it back.
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Reply {
    pub stats: ReplyStats,
    pub usage: Usage,
    pub tool_calls: Vec<ToolCall>,
    /// The reply as a message, for the next request to the same server.
    pub message: Value,
}

/// Rough number of tokens in a list of messages.
pub fn estimate_input(messages: &[Value]) -> i64 {
    messages.iter().map(message_size).sum::<usize>() as i64 / 4
}

/// Characters in a message. An image counts as 4000, whatever its file size, because it
/// costs about 1000 tokens.
pub fn message_size(message: &Value) -> usize {
    match &message["content"] {
        Value::Array(parts) => parts.iter().map(|p| p["text"].as_str().map_or(4000, str::len)).sum(),
        _ => message.to_string().len(),
    }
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
    // OpenAI's newer models only take tools through its other interface.
    let use_responses = tools.is_some() && on_host(base_url, "api.openai.com");
    let client = client()?;
    let (url, mut payload) = if use_responses {
        (endpoint(base_url, "responses"), responses::payload(model, messages, temperature, tools))
    } else {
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
        (endpoint(base_url, "chat/completions"), payload)
    };

    loop {
        let mut req = client.post(&url).json(&payload);
        if !api_key.is_empty() {
            req = req.bearer_auth(api_key);
        }
        let resp = req.send().await.map_err(|e| e.to_string())?;
        let status = resp.status();
        if status.is_success() {
            let mut reply = stream_sse(resp, use_responses, on_event).await?;
            if reply.usage.input == 0 {
                reply.usage.input = estimate_input(messages);
            }
            return Ok(reply);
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

/// A reply being put together.
#[derive(Default)]
pub struct Draft {
    pub text: String,
    /// Some servers insist on getting the model's reasoning back along with its tool calls.
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Option<Usage>,
    pub tokens_per_sec: Option<f64>,
    /// Only from OpenAI's Responses interface: what has to be sent back.
    pub items: Vec<Value>,
}

impl Draft {
    /// Take in one event of a chat completion.
    fn add(&mut self, v: &Value) -> Result<Option<ChatEvent>, String> {
        if v.get("error").is_some_and(|e| !e.is_null()) {
            return Err(raw_body(v));
        }
        let usage = &v["usage"];
        if let Some(output) = usage["completion_tokens"].as_i64() {
            let cached = usage["prompt_tokens_details"]["cached_tokens"].as_i64().or(usage["prompt_cache_hit_tokens"].as_i64());
            self.usage = Some(Usage { input: usage["prompt_tokens"].as_i64().unwrap_or(0), cached: cached.unwrap_or(0), output });
        }
        // LM Studio and llama.cpp can report the speed themselves.
        let reported = v["stats"]["tokens_per_second"].as_f64().or(v["timings"]["predicted_per_second"].as_f64());
        self.tokens_per_sec = reported.or(self.tokens_per_sec);

        let delta = &v["choices"][0]["delta"];
        let text = |field: &str| delta[field].as_str().filter(|t| !t.is_empty());
        let calls = delta["tool_calls"].as_array().filter(|c| !c.is_empty());
        for call in calls.into_iter().flatten() {
            add_tool_call(&mut self.tool_calls, call);
        }
        if let Some(reasoning) = text("reasoning_content") {
            self.reasoning.push_str(reasoning);
        }
        Ok(if let Some(t) = text("content") {
            self.text.push_str(t);
            Some(ChatEvent::Text(t.to_string()))
        } else if text("reasoning_content").is_some() || text("reasoning").is_some() || calls.is_some() {
            Some(ChatEvent::Thinking)
        } else {
            None
        })
    }

    /// The reply as a message for the next request.
    fn message(&self) -> Value {
        let mut message = json!({ "role": "assistant", "content": self.text });
        if !self.tool_calls.is_empty() {
            message["tool_calls"] = self
                .tool_calls
                .iter()
                .map(|c| {
                    let mut call = c.extra.clone();
                    call.insert("id".into(), c.id.clone().into());
                    call.insert("type".into(), "function".into());
                    call.insert("function".into(), json!({ "name": c.name, "arguments": c.arguments }));
                    Value::Object(call)
                })
                .collect();
        }
        if !self.reasoning.is_empty() {
            message["reasoning_content"] = self.reasoning.clone().into();
        }
        if !self.items.is_empty() {
            message[responses::ITEMS] = self.items.clone().into();
        }
        message
    }
}

async fn stream_sse(
    resp: reqwest::Response,
    use_responses: bool,
    on_event: &mut (dyn FnMut(ChatEvent) + Send),
) -> Result<Reply, String> {
    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    let mut draft = Draft::default();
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
            let event = if use_responses { responses::add(&mut draft, &v)? } else { draft.add(&v)? };
            let Some(event) = event else { continue };
            pieces += 1;
            last = Instant::now();
            first.get_or_insert(last);
            on_event(event);
        }
    }

    let Some(first) = first else {
        return Err("the server sent an empty reply".into());
    };
    let tokens = draft.usage.map(|u| u.output);
    let stats = ReplyStats {
        tokens,
        // Without a token count, assume one token per piece, as most servers send.
        tokens_per_sec: draft.tokens_per_sec.or_else(|| speed(tokens.unwrap_or(pieces), last - first)),
    };
    let usage = draft.usage.unwrap_or(Usage { output: pieces, ..Usage::default() });
    Ok(Reply { stats, usage, message: draft.message(), tool_calls: draft.tool_calls })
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
    for (name, value) in part.as_object().into_iter().flatten() {
        if !["index", "id", "type", "function"].contains(&name.as_str()) && !value.is_null() {
            call.extra.insert(name.clone(), value.clone());
        }
    }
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

pub fn raw_body(v: &Value) -> String {
    v.get("error")
        .and_then(|e| e.get("message").unwrap_or(e).as_str())
        .unwrap_or("unknown error")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connections_without_encryption() {
        for url in ["http://api.example.com/v1", " HTTP://8.8.8.8:1234/v1", "http://localhost@evil.example/v1", "http://evil.example?x.local"] {
            assert!(is_exposed(url), "{url}");
        }
        for url in ["https://api.example.com/v1", "http://localhost:1234/v1", "http://192.168.1.20:1234", "http://my-pc:1234/v1", "http://[::1]:1234", "", "api.example.com"] {
            assert!(!is_exposed(url), "{url}");
        }
        let url = |text: &str| reqwest::Url::parse(text).unwrap();
        assert!(loses_encryption(&url("https://a.example/v1"), &url("http://a.example/v1")));
        assert!(!loses_encryption(&url("http://a.example/v1"), &url("https://a.example/v1")));
        assert!(!loses_encryption(&url("https://a.example/v1"), &url("https://b.example/v1")));
    }

    #[test]
    fn addresses_with_and_without_a_version() {
        for url in ["http://localhost:1234", "http://localhost:1234/", "http://localhost:1234/v1", " http://localhost:1234/v1/ "] {
            assert_eq!(endpoint(url, "models"), "http://localhost:1234/v1/models");
        }
        for (url, expected) in [
            ("https://openrouter.ai/api/v1", "https://openrouter.ai/api/v1/models"),
            ("https://api.z.ai/api/paas/v4/", "https://api.z.ai/api/paas/v4/models"),
            ("https://generativelanguage.googleapis.com/v1beta/openai", "https://generativelanguage.googleapis.com/v1beta/openai/models"),
            ("https://api.deepseek.com", "https://api.deepseek.com/v1/models"),
            ("https://v2.example.com/value", "https://v2.example.com/value/v1/models"),
        ] {
            assert_eq!(endpoint(url, "models"), expected);
        }
        assert!(on_host("https://api.openai.com/v1", "api.openai.com") && on_host(" api.openai.com:443/v1", "api.openai.com"));
        assert!(!on_host("https://api.openai.com.example.org/v1", "api.openai.com") && !on_host("http://localhost/api.openai.com", "api.openai.com"));
    }

    #[test]
    fn lm_studio_context_prefers_loaded_size() {
        assert_eq!(lm_studio_context(&json!({ "max_context_length": 32768 })), Some(32768));
        assert_eq!(lm_studio_context(&json!({ "max_context_length": 32768, "loaded_context_length": 4096 })), Some(4096));
        assert_eq!(lm_studio_context(&json!({ "state": "not-loaded", "max_context_length": 262144 })), Some(32768));
        assert_eq!(lm_studio_context(&json!({ "state": "not-loaded", "max_context_length": 8192 })), Some(8192));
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
            b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":100,\"completion_tokens\":42,\"prompt_tokens_details\":{\"cached_tokens\":60}}}\n\ndata: [DONE]\n\n".to_vec(),
        ]);
        let reply = result.unwrap();
        assert_eq!(reply.usage, Usage { input: 100, cached: 60, output: 42 });
        assert_eq!(reply.message, json!({ "role": "assistant", "content": text, "reasoning_content": "hmm" }));
        let stats = reply.stats;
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
    fn what_a_server_adds_is_sent_back() {
        let signature = json!({ "google": { "thought_signature": "abc" } });
        let mut draft = Draft::default();
        let call = json!({ "index": 0, "id": "a", "type": "function", "function": { "name": "f", "arguments": "{}" }, "extra_content": signature });
        assert!(matches!(draft.add(&json!({ "choices": [{ "delta": { "tool_calls": [call] } }] })), Ok(Some(ChatEvent::Thinking))));
        let message = draft.message();
        assert_eq!(message["tool_calls"][0]["extra_content"], signature);
        assert_eq!(message["tool_calls"][0]["function"], json!({ "name": "f", "arguments": "{}" }));
        assert!(message.get("reasoning_content").is_none() && message.get(responses::ITEMS).is_none());

        // DeepSeek names the cached part differently.
        draft.add(&json!({ "choices": [], "usage": { "prompt_tokens": 9, "completion_tokens": 1, "prompt_cache_hit_tokens": 4 } })).unwrap();
        assert_eq!(draft.usage, Some(Usage { input: 9, cached: 4, output: 1 }));
    }

    #[test]
    fn input_is_estimated_without_counting_image_files() {
        let image = json!({ "role": "user", "content": [{ "type": "text", "text": "hi!!" }, { "type": "image_url", "image_url": { "url": "x".repeat(99_999) } }] });
        assert_eq!(estimate_input(&[image]), 1001);
        let reply = stream(vec![delta("content", "a"), delta("content", "b")]).0.unwrap();
        assert_eq!(reply.usage, Usage { input: 0, cached: 0, output: 2 });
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
