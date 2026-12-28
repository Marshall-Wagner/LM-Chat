// OpenAI's Responses interface. Its newer models can't use tools through the chat
// completions interface that every other server has.

use crate::providers::{raw_body, ChatEvent, Draft, ToolCall, Usage};
use serde_json::{json, Value};

/// Field of an assistant message that holds the original items of the reply.
pub const ITEMS: &str = "response_items";

/// Turn a chat completions request into one for this interface.
pub fn payload(model: &str, messages: &[Value], temperature: f64, tools: Option<&Value>) -> Value {
    let mut instructions = Vec::new();
    let mut input = Vec::new();
    for m in messages {
        let content = &m["content"];
        match m["role"].as_str() {
            Some("system") => instructions.push(content.as_str().unwrap_or_default()),
            Some("tool") => input.push(json!({ "type": "function_call_output", "call_id": m["tool_call_id"], "output": content })),
            _ if m[ITEMS].is_array() => input.extend(m[ITEMS].as_array().into_iter().flatten().cloned()),
            _ => {
                let content = match content {
                    Value::Array(parts) => parts
                        .iter()
                        .map(|p| match p["type"].as_str() {
                            Some("image_url") => json!({ "type": "input_image", "image_url": p["image_url"]["url"] }),
                            _ => json!({ "type": "input_text", "text": p["text"] }),
                        })
                        .collect(),
                    text => text.clone(),
                };
                input.push(json!({ "role": m["role"], "content": content }));
            }
        }
    }
    let tools: Vec<Value> = tools
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|t| {
            let mut tool = t["function"].clone();
            tool["type"] = "function".into();
            // Strict tools can't have optional parameters.
            tool["strict"] = false.into();
            tool
        })
        .collect();
    json!({
        "model": model,
        "instructions": instructions.join("\n\n"),
        "input": input,
        "tools": tools,
        "temperature": temperature,
        "stream": true,
        // Don't keep the conversation on OpenAI's side.
        "store": false,
    })
}

/// Take in one event of the stream.
pub fn add(draft: &mut Draft, v: &Value) -> Result<Option<ChatEvent>, String> {
    let kind = v["type"].as_str().unwrap_or_default();
    match kind {
        "error" => return Err(v["message"].as_str().map_or_else(|| raw_body(v), String::from)),
        "response.failed" => return Err(raw_body(&v["response"])),
        "response.output_text.delta" | "response.refusal.delta" => {
            let text = v["delta"].as_str().unwrap_or_default();
            draft.text.push_str(text);
            return Ok((!text.is_empty()).then(|| ChatEvent::Text(text.into())));
        }
        "response.output_item.done" => {
            let item = &v["item"];
            if item["type"] == "function_call" {
                let field = |name: &str| item[name].as_str().unwrap_or_default().to_string();
                draft.tool_calls.push(ToolCall { id: field("call_id"), name: field("name"), arguments: field("arguments"), ..Default::default() });
            }
            draft.items.push(item.clone());
        }
        "response.completed" | "response.incomplete" => {
            let usage = &v["response"]["usage"];
            if let Some(output) = usage["output_tokens"].as_i64() {
                draft.usage = Some(Usage {
                    input: usage["input_tokens"].as_i64().unwrap_or(0),
                    cached: usage["input_tokens_details"]["cached_tokens"].as_i64().unwrap_or(0),
                    output,
                });
            }
        }
        _ => {}
    }
    let busy = kind.starts_with("response.reasoning") || kind.starts_with("response.function_call_arguments") || kind == "response.output_item.added";
    Ok(busy.then_some(ChatEvent::Thinking))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_converted() {
        let items = json!([{ "type": "reasoning", "encrypted_content": "x" }, { "type": "function_call", "call_id": "c1", "name": "f", "arguments": "{}" }]);
        let messages = [
            json!({ "role": "system", "content": "Be brief." }),
            json!({ "role": "user", "content": [{ "type": "text", "text": "look" }, { "type": "image_url", "image_url": { "url": "data:image/png;base64,AA" } }] }),
            json!({ "role": "assistant", "content": "", "tool_calls": [], ITEMS: items }),
            json!({ "role": "tool", "tool_call_id": "c1", "content": "done" }),
            json!({ "role": "assistant", "content": "Older reply" }),
        ];
        let tools = json!([{ "type": "function", "function": { "name": "f", "description": "d", "parameters": { "type": "object" } } }]);
        let got = payload("m", &messages, 0.5, Some(&tools));
        assert_eq!((&got["instructions"], &got["store"], &got["stream"]), (&json!("Be brief."), &json!(false), &json!(true)));
        assert_eq!(got["tools"], json!([{ "type": "function", "name": "f", "description": "d", "parameters": { "type": "object" }, "strict": false }]));
        assert_eq!(
            got["input"],
            json!([
                { "role": "user", "content": [{ "type": "input_text", "text": "look" }, { "type": "input_image", "image_url": "data:image/png;base64,AA" }] },
                { "type": "reasoning", "encrypted_content": "x" },
                { "type": "function_call", "call_id": "c1", "name": "f", "arguments": "{}" },
                { "type": "function_call_output", "call_id": "c1", "output": "done" },
                { "role": "assistant", "content": "Older reply" },
            ])
        );
    }

    #[test]
    fn events_become_a_reply() {
        let mut draft = Draft::default();
        let call = json!({ "type": "function_call", "id": "fc", "call_id": "c1", "name": "f", "arguments": "{\"a\":1}" });
        let (mut text, mut thinking) = (String::new(), 0);
        for event in [
            json!({ "type": "response.created", "response": {} }),
            json!({ "type": "response.output_item.added", "item": { "type": "reasoning" } }),
            json!({ "type": "response.output_item.done", "item": { "type": "reasoning", "encrypted_content": "x" } }),
            json!({ "type": "response.output_text.delta", "delta": "Hel" }),
            json!({ "type": "response.output_text.delta", "delta": "lo" }),
            json!({ "type": "response.function_call_arguments.delta", "delta": "{" }),
            json!({ "type": "response.output_item.done", "item": call }),
            json!({ "type": "response.completed", "response": { "usage": { "input_tokens": 75, "input_tokens_details": { "cached_tokens": 5 }, "output_tokens": 20 } } }),
        ] {
            match add(&mut draft, &event).unwrap() {
                Some(ChatEvent::Text(t)) => text.push_str(&t),
                Some(ChatEvent::Thinking) => thinking += 1,
                None => {}
            }
        }
        assert_eq!((text.as_str(), thinking), ("Hello", 2));
        assert_eq!(draft.usage, Some(Usage { input: 75, cached: 5, output: 20 }));
        assert_eq!(draft.items.len(), 2);
        let c = &draft.tool_calls[0];
        assert_eq!((c.id.as_str(), c.name.as_str(), c.arguments.as_str()), ("c1", "f", "{\"a\":1}"));

        assert!(add(&mut draft, &json!({ "type": "error", "message": "too long" })).is_err_and(|e| e == "too long"));
        let failed = json!({ "type": "response.failed", "response": { "error": { "message": "no credit" } } });
        assert!(add(&mut draft, &failed).is_err_and(|e| e == "no credit"));
    }
}
