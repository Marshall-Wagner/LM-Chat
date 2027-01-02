// Context window sizes and history trimming.

/// Rough number of tokens, rather too many than too few: a chat that turns out longer than
/// expected doesn't fit. Code has about three characters per token, Chinese about one.
pub fn estimate_tokens(text: &str) -> usize {
    let ascii = text.bytes().filter(u8::is_ascii).count();
    let other = text.chars().count() - ascii;
    (ascii.div_ceil(3) + other).max(1)
}

/// For online services that don't report a size, if there is no price list to look it up in.
/// Models at home get the size their server gives them, whatever they are called.
fn known_context_size(model: &str) -> Option<usize> {
    const SIZES: [(&str, usize); 10] = [
        ("gpt-4o", 128_000),
        ("gpt-4.1", 1_000_000),
        ("gpt-5", 400_000),
        ("gpt-6", 1_000_000),
        ("claude-", 200_000),
        ("gemini-", 1_000_000),
        ("deepseek-v4", 1_000_000),
        ("glm-5", 200_000),
        ("grok-4", 500_000),
        ("kimi-k", 256_000),
    ];
    let name = model.rsplit('/').next()?.to_lowercase();
    SIZES.iter().find(|(start, _)| name.starts_with(start)).map(|(_, size)| *size)
}

pub fn detect_context_size(model: &str, provider_metadata: Option<usize>) -> usize {
    provider_metadata.or_else(|| known_context_size(model)).unwrap_or(8_192)
}

/// Indices of the most recent messages that fit in the budget. The last message
/// is always kept, even if it is too long on its own.
pub fn trim_to_budget(messages: &[String], budget_tokens: usize, reserve_for_reply: usize) -> Vec<usize> {
    let budget = budget_tokens.saturating_sub(reserve_for_reply);

    let mut kept: Vec<usize> = Vec::new();
    let mut used = 0usize;

    for (i, m) in messages.iter().enumerate().rev() {
        let t = estimate_tokens(m);
        if used + t > budget && !kept.is_empty() {
            break;
        }
        kept.push(i);
        used += t;
        if i == 0 {
            break;
        }
    }

    kept.reverse();
    kept
}

/// Cuts a long text into parts of at most `max` tokens, if possible between paragraphs, or else
/// between lines, sentences or words. Together they are the whole text.
pub fn split_text(text: &str, max: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(end) = end_of_budget(rest, max) {
        let window = &rest[..end];
        // A very short part would be a waste, so a better place has to be in the second half.
        let after = |marks: &[&str]| marks.iter().filter_map(|m| window.rfind(m).map(|at| at + m.len())).max().filter(|at| *at > end / 2);
        let at = after(&["\n\n"])
            .or_else(|| after(&["\n"]))
            .or_else(|| after(&[". ", "! ", "? ", "\u{3002}", "\u{ff01}", "\u{ff1f}"]))
            .or_else(|| after(&[" "]))
            .unwrap_or(end);
        let (part, next) = rest.split_at(at);
        parts.push(part);
        rest = next;
    }
    if !rest.trim().is_empty() || parts.is_empty() {
        parts.push(rest);
    }
    parts
}

/// Where the text goes over the budget, counted like in `estimate_tokens`. None if it fits.
fn end_of_budget(text: &str, max: usize) -> Option<usize> {
    let (mut ascii, mut other) = (0usize, 0usize);
    for (at, c) in text.char_indices() {
        if c.is_ascii() { ascii += 1 } else { other += 1 }
        if ascii.div_ceil(3) + other > max.max(1) {
            return Some(at);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oldest_messages_are_left_out_first() {
        let messages: Vec<String> = (0..10).map(|_| "a".repeat(300)).collect(); // 100 tokens each
        assert_eq!(trim_to_budget(&messages, 1100, 100), (0..10).collect::<Vec<_>>());
        assert_eq!(trim_to_budget(&messages, 450, 100), [7, 8, 9]);
        // The question itself always goes out.
        assert_eq!(trim_to_budget(&messages, 50, 100), [9]);
    }

    #[test]
    fn long_texts_are_cut_where_it_hurts_least() {
        let paragraph = "One sentence here. Another one there.\n\n";
        let text = paragraph.repeat(20);
        let parts = split_text(&text, 60);
        assert!(parts.len() > 3 && parts.iter().all(|p| p.ends_with("\n\n") && estimate_tokens(p) <= 60), "{parts:?}");
        assert_eq!(parts.concat(), text);
        assert_eq!(split_text("a short one\n", 60), ["a short one\n"]);
        assert_eq!(split_text("", 60), [""]);
        // Without line breaks, without spaces, and with characters that take several bytes
        assert!(split_text(&"Some words in a row. ".repeat(40), 50)[..3].iter().all(|p| p.ends_with(". ")));
        for text in ["x".repeat(1000), "\u{4f60}\u{597d}\u{3002}".repeat(300), "\u{1f600}".repeat(99)] {
            let parts = split_text(&text, 50);
            assert!(parts.len() > 1 && parts.iter().all(|p| !p.is_empty() && estimate_tokens(p) <= 50));
            assert_eq!(parts.concat(), text);
        }
    }

    #[test]
    fn tokens_are_not_underestimated() {
        assert_eq!((estimate_tokens(""), estimate_tokens("let x = 1;")), (1, 4));
        assert_eq!(estimate_tokens("\u{4f60}\u{597d}"), 2);
    }

    #[test]
    fn what_the_server_says_comes_first() {
        assert_eq!(detect_context_size("gpt-5.4", Some(32_768)), 32_768);
        assert_eq!(detect_context_size("anthropic/claude-sonnet-5", None), 200_000);
        assert_eq!(detect_context_size("some-local-model", None), 8_192);
    }
}
