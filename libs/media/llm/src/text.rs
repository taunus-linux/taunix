//! Model answers come as Markdown; the bubbles show plain text. This keeps what reads well as plain
//! text (paragraphs, numbered lists) and drops the markup that would show as noise.

/// Plain text for a bubble.
pub fn display(md: &str) -> String {
    let mut out = Vec::new();
    let mut in_code = false;
    for line in md.trim().lines() {
        let t = line.trim_start();
        if t.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push(line.to_string());
            continue;
        }
        let indent = &line[..line.len() - t.len()];
        let body = if let Some(h) = t.strip_prefix('#') {
            h.trim_start_matches('#').trim_start().to_string()
        } else if let Some(b) =
            t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("+ "))
        {
            format!("{indent}• {b}")
        } else if t == "---" || t == "***" {
            continue;
        } else {
            line.to_string()
        };
        out.push(inline(&body));
    }
    // no runs of empty lines
    let mut text = out.join("\n");
    while text.contains("\n\n\n") {
        text = text.replace("\n\n\n", "\n\n");
    }
    text
}

/// `**bold**`, `__bold__`, `` `code` `` -> their text. Single `*`/`_` stay (they are often meant).
fn inline(s: &str) -> String {
    s.replace("**", "").replace("__", "").replace('`', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_to_plain() {
        let md = concat!(
            "## Fun fact\n\nOctopuses have **three** hearts.\n\n\n\n",
            "- one\n* two\n  - nested\n---\n`x = 1`\n```\nfn main() {}\n```"
        );
        let plain = concat!(
            "Fun fact\n\nOctopuses have three hearts.\n\n",
            "• one\n• two\n  • nested\nx = 1\nfn main() {}"
        );
        assert_eq!(display(md), plain);
        assert_eq!(display("2 * 3 = 6"), "2 * 3 = 6");
        assert_eq!(display(""), "");
    }
}
