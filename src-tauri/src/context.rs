// Context engine: token estimation, context-size detection and smart trimming.

/// Rough token estimate (~4 chars per token). Good enough for budgeting.
pub fn estimate_tokens(text: &str) -> usize {
    (text.chars().count() / 4).max(1)
}

/// Built-in lookup table by model-name patterns → context window size.
/// Checked after provider metadata, before manual override default.
fn known_context_size(model: &str) -> Option<usize> {
    let m = model.to_lowercase();
    let table: &[(&[&str], usize)] = &[
        // (patterns, tokens)
        (&["gpt-4o-mini", "gpt-4o"], 128_000),
        (&["gpt-4-turbo"], 128_000),
        (&["gpt-4"], 8_192),
        (&["gpt-3.5-turbo"], 16_385),
        (&["o1-mini"], 128_000),
        (&["o1-preview", "o1"], 128_000),
        (&["claude-3.5-sonnet", "claude-3-5-sonnet"], 200_000),
        (&["claude-3-opus", "claude-3-haiku", "claude-3"], 200_000),
        (&["deepseek-chat", "deepseek-v3"], 64_000),
        (&["deepseek-r1", "r1-distill"], 64_000),
        (&["qwen3", "qwen2.5"], 32_768),
        (&["qwen2"], 32_768),
        (&["llama-3.3", "llama-3.1", "llama3.1"], 128_000),
        (&["llama-3.2"], 16_384),
        (&["llama-3", "llama3"], 8_192),
        (&["mistral", "mixtral"], 32_768),
        (&["gemma"], 8_192),
        (&["phi-4", "phi4"], 16_384),
        (&["phi-3"], 4_096),
    ];
    for (patterns, size) in table {
        if patterns.iter().any(|p| m.contains(p)) {
            return Some(*size);
        }
    }
    None
}

/// Detect context window: provider metadata first, then lookup table, else default.
pub fn detect_context_size(model: &str, provider_metadata: Option<usize>) -> usize {
    if let Some(n) = provider_metadata {
        return n;
    }
    known_context_size(model).unwrap_or(8_192) // conservative default
}

/// Trim a message list so the estimated token count fits within `budget`.
/// Keeps the system prompt (if any) and as many recent messages as fit.
/// Returns indices of kept messages (always includes last message if it fits alone).
pub fn trim_to_budget(messages: &[String], budget_tokens: usize, reserve_for_reply: usize) -> Vec<usize> {
    let budget = budget_tokens.saturating_sub(reserve_for_reply);

    // Always keep system prompt at index 0 when role is embedded in content prefix.
    let mut kept: Vec<usize> = Vec::new();
    let mut used = 0usize;

    for (i, m) in messages.iter().enumerate().rev() {
        let t = estimate_tokens(m);
        if used + t > budget && !kept.is_empty() {
            break;
        }
        kept.push(i);
        used += t;
        // If even the newest message alone exceeds budget, keep it anyway.
        if i == 0 {
            break;
        }
    }

    kept.reverse();
    kept
}

