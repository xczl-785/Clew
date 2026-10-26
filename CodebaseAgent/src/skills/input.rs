//! Mentions are plain prose tokens: `$` plus an ASCII name. Examples are inert.
pub fn skill_mentions(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let bytes = trimmed.as_bytes();
        let run = bytes
            .first()
            .map_or(0, |first| bytes.iter().take_while(|b| *b == first).count());
        if let Some((marker, length)) = fence {
            if bytes.first() == Some(&marker) && run >= length {
                fence = None;
            }
            continue;
        }
        if matches!(bytes.first(), Some(b'`' | b'~')) && run >= 3 {
            fence = Some((bytes[0], run));
            continue;
        }
        // Markdown block quotations and indented code are examples, not requests.
        if trimmed.starts_with('>') || line.starts_with("    ") || line.starts_with('\t') {
            continue;
        }
        let bytes = line.as_bytes();
        let mut index = 0;
        let mut code = 0;
        let mut quote: Option<&[u8]> = None;
        while index < bytes.len() {
            let byte = bytes[index];
            if byte == b'\\' {
                index += 2;
                continue;
            }
            if byte == b'`' {
                let length = bytes[index..].iter().take_while(|b| **b == b'`').count();
                if code == 0 {
                    code = length;
                } else if code == length {
                    code = 0;
                }
                index += length;
                continue;
            }
            if code != 0 {
                index += 1;
                continue;
            }
            if let Some(close) = quote {
                if bytes[index..].starts_with(close) {
                    quote = None;
                    index += close.len();
                    continue;
                }
                index += 1;
                continue;
            }
            if let Some((open, close)) = [("“", "”"), ("‘", "’"), ("「", "」")]
                .into_iter()
                .find(|(open, _)| bytes[index..].starts_with(open.as_bytes()))
            {
                quote = Some(close.as_bytes());
                index += open.len();
                continue;
            }
            if matches!(byte, b'\'' | b'"')
                && (index == 0 || !bytes[index - 1].is_ascii_alphanumeric())
            {
                quote = Some(if byte == b'\'' { b"'" } else { b"\"" });
                index += 1;
                continue;
            }
            let boundary = index == 0
                || (!bytes[index - 1].is_ascii_alphanumeric()
                    && !matches!(bytes[index - 1], b'_' | b'$' | b'\\'));
            if byte == b'$' && boundary && bytes.get(index + 1).is_some_and(u8::is_ascii_alphabetic)
            {
                let start = index + 1;
                index = start;
                while bytes
                    .get(index)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                {
                    index += 1;
                }
                let name = &line[start..index];
                if !names.iter().any(|old| old == name) {
                    names.push(name.to_owned());
                }
            } else {
                index += 1;
            }
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prose_mentions_preserve_order_and_deduplicate() {
        assert_eq!(
            skill_mentions("Use $review-code, then $test_2 and $review-code."),
            ["review-code", "test_2"]
        );
    }
    #[test]
    fn examples_escapes_and_code_do_not_authorize() {
        assert_eq!(
            skill_mentions(
                "\\$escape `$inline` ``$code ` inner`` '$single' \"$double\"\n> $quote\n    $indent\n```rust\n$fenced\n```\n~~~\n$tilde\n~~~\nUse $real"
            ),
            ["real"]
        );
    }
    #[test]
    fn variables_and_currency_are_not_mentions() {
        assert_eq!(
            skill_mentions("abc$name $$math $123 $ $valid don't lose $other"),
            ["valid", "other"]
        );
    }
    #[test]
    fn typographic_quoted_examples_are_inert() {
        assert_eq!(
            skill_mentions("例如 “$example” 或 ‘$example2’，然后使用 $real"),
            ["real"]
        );
    }
}
