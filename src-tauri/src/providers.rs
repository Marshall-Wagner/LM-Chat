// OpenAI-compatible provider adapter: model listing, context-size detection,
// chat completions with SSE streaming and HTTP 400 auto-retry.

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    /// detected context window (None if unknown)
    pub context_length: Option<usize>,
}

/// Fetch /v1/models from an OpenAI-compatible server.
/// For OpenRouter-style servers we also try /api/v1/models for context_length.
pub async fn fetch_models(base_url: &str, api_key: &str) -> Result<Vec<ModelInfo>, String> {
    let client = reqwest::Client::new();

    // 1) Standard OpenAI-compatible endpoint
    let url = format!("{}/v1/models", base_url.trim_end_matches('/'));
    let mut req = client.get(&url);
    if !api_key.is_empty() {
        req = req.bearer_auth(api_key);
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    let body: Value = resp.json().await.map_err(|e| e.to_string())?;

    if !status.is_success() {
        return Err(format!("HTTP {}: {}", status.as_u16(), raw_body(&body)));
    }

    let mut models: Vec<ModelInfo> = Vec::new();
    if let Some(data) = body.get("data").and_then(|d| d.as_array()) {
        for m in data {
            if let Some(id) = m.get("id").and_then(|i| i.as_str()) {
                models.push(ModelInfo { id: id.to_string(), context_length: None });
            }
        }
    }

    // 2) OpenRouter metadata endpoint (has context_length per model)
    if base_url.contains("openrouter") || body.get("data").is_some() {
        let or_url = format!("{}/api/v1/models", base_url.trim_end_matches('/'));
        if let Ok(or_resp) = client.get(&or_url).send().await {
            if let Ok(or_body) = or_resp.json::<Value>().await {
                if let Some(data) = or_body.get("data").and_then(|d| d.as_array()) {
                    for m in data {
                        let id = m.get("id").and_then(|i| i.as_str()).unwrap_or("");
                        let ctx = m.get("context_length").and_then(|c| c.as_u64());
                        if let Some(entry) = models.iter_mut().find(|e| e.id == id) {
                            entry.context_length = ctx.map(|c| c as usize);
                        } else if !id.is_empty() {
                            models.push(ModelInfo { id: id.to_string(), context_length: ctx.map(|c| c as usize) });
                        }
                    }
                }
            }
        }
    }

    // 3) LM Studio metadata: /api/v0/models carries loaded-model context_length,
    //    /v1/models can carry max_context_length / n_ctx (newer builds).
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

    let lms_url = format!("{}/api/v0/models", base_url.trim_end_matches('/'));
    if let Ok(lms_resp) = client.get(&lms_url).send().await {
        if let Ok(lms_body) = lms_resp.json::<Value>().await {
            if let Some(data) = lms_body.get("data").and_then(|d| d.as_array()) {
                for m in data {
                    let id = m.get("id").and_then(|i| i.as_str()).unwrap_or("");
                    let ctx = m.get("context_length").and_then(|c| c.as_u64()).map(|c| c as usize);
                    if let Some(entry) = models.iter_mut().find(|e| e.id == id) {
                        if entry.context_length.is_none() {
                            entry.context_length = ctx;
                        }
                    } else if !id.is_empty() && ctx.is_some() {
                        models.push(ModelInfo { id: id.to_string(), context_length: ctx });
                    }
                }
            }
        }
    }

    Ok(models)
}

/// Convenience: the `data` array of an OpenAI-style models response.
fn body_data(body: &Value) -> Vec<Value> {
    body.get("data").and_then(|d| d.as_array()).cloned().unwrap_or_default()
}

/// Test connectivity: fetch models and report count.
pub async fn test_connection(base_url: &str, api_key: &str) -> Result<usize, String> {
    let models = fetch_models(base_url, api_key).await?;
    Ok(models.len())
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatChunk {
    /// delta text for this chunk
    pub delta: String,
    pub done: bool,
}

/// Send a chat completion request with streaming. Calls `on_chunk` per SSE delta.
/// Handles HTTP 400 auto-retry:
///   - context overflow → caller trims (we surface the raw error)
///   - unsupported params → retry once without temperature/top_p/tools
pub async fn chat_stream(
    base_url: &str,
    api_key: &str,
    model: &str,
    messages: &[Value],
    temperature: f64,
    tools: Option<&Value>,
    on_chunk: &mut (dyn FnMut(ChatChunk) + Send),
) -> Result<(), String> {
    let client = reqwest::Client::new();
    let url = format!("{}/v1/chat/completions", base_url.trim_end_matches('/'));

    let mut payload = json!({
        "model": model,
        "messages": messages,
        "temperature": temperature,
        "stream": true,
    });
    if let Some(t) = tools {
        payload["tools"] = t.clone();
    }

    let do_request = |payload: Value| {
        let client = client.clone();
        let url = url.clone();
        let key = api_key.to_string();
        async move {
            let mut req = client.post(&url).json(&payload);
            if !key.is_empty() {
                req = req.bearer_auth(&key);
            }
            req.send().await.map_err(|e| e.to_string())
        }
    };

    let resp = do_request(payload.clone()).await?;
    let status = resp.status();

    // 400 handling: read body, decide whether to retry without optional params.
    if status.as_u16() == 400 {
        let raw = resp.text().await.unwrap_or_default();
        let lower = raw.to_lowercase();
        let unsupported_param = ["temperature", "top_p", "tools", "unsupported parameter", "unknown parameter"]
            .iter()
            .any(|p| lower.contains(p));

        if unsupported_param {
            // Retry once without temperature/tools.
            payload.as_object_mut().map(|o| {
                o.remove("temperature");
                o.remove("top_p");
                o.remove("tools");
            });
            let resp2 = do_request(payload).await?;
            if !resp2.status().is_success() {
                let raw2 = resp2.text().await.unwrap_or_default();
                return Err(format!("HTTP 400 (after retry): {}", raw2));
            }
            return stream_sse(resp2, on_chunk).await;
        }

        // Otherwise surface the raw error body so the UI can show it.
        return Err(format!("HTTP 400: {}", raw));
    }

    if !status.is_success() {
        let raw = resp.text().await.unwrap_or_default();
        return Err(format!("HTTP {}: {}", status.as_u16(), raw));
    }

    stream_sse(resp, on_chunk).await
}

async fn stream_sse(
    resp: reqwest::Response,
    on_chunk: &mut (dyn FnMut(ChatChunk) + Send),
) -> Result<(), String> {
    let mut stream = resp.bytes_stream();
    let mut buf = String::new();

    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| e.to_string())?;
        buf.push_str(&String::from_utf8_lossy(&bytes));

        // Process complete SSE lines.
        while let Some(pos) = buf.find('\n') {
            let line = buf[..pos].trim().to_string();
            buf.drain(..=pos);

            if let Some(data) = line.strip_prefix("data: ") {
                if data.trim() == "[DONE]" {
                    on_chunk(ChatChunk { delta: String::new(), done: true });
                    return Ok(());
                }
                if let Ok(v) = serde_json::from_str::<Value>(data) {
                    let delta = v["choices"][0]["delta"]["content"]
                        .as_str()
                        .unwrap_or("")
                        .to_string();
                    // Tool calls arrive as deltas too; forward raw JSON for the agent loop.
                    if let Some(tcs) = v["choices"][0]["delta"].get("tool_calls") {
                        on_chunk(ChatChunk { delta: format!("__TOOLCALLS__{}", serde_json::to_string(tcs).unwrap_or_default()), done: false });
                        continue;
                    }
                    if !delta.is_empty() {
                        on_chunk(ChatChunk { delta, done: false });
                    }
                }
            }
        }
    }

    on_chunk(ChatChunk { delta: String::new(), done: true });
    Ok(())
}

fn raw_body(v: &Value) -> String {
    v.get("error")
        .and_then(|e| e.get("message"))
        .and_then(|m| m.as_str())
        .unwrap_or("unknown error")
        .to_string()
}