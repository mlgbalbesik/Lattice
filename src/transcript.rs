//! Small, deterministic subset of Markdown for agent output. Links and images
//! remain inert text: a generated message cannot fetch an external resource.
use gpui::{FontWeight, HighlightStyle, StyledText, rgb};

#[derive(Debug, PartialEq)]
pub enum Block {
    Text(String),
    Heading(String),
    Code { language: String, source: String },
}

fn flush(out: &mut Vec<Block>, text: &mut String) {
    if !text.is_empty() {
        out.push(Block::Text(std::mem::take(text)));
    }
}

pub fn parse(value: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut language = None;
    for line in value.lines() {
        let trimmed = line.trim_start();
        if let Some(tag) = trimmed.strip_prefix("```") {
            if let Some(lang) = language.take() {
                out.push(Block::Code {
                    language: lang,
                    source: std::mem::take(&mut text),
                });
            } else {
                flush(&mut out, &mut text);
                language = Some(
                    tag.split_whitespace()
                        .next()
                        .unwrap_or("code")
                        .chars()
                        .take(32)
                        .collect(),
                );
            }
        } else if language.is_some() {
            text.push_str(line);
            text.push('\n');
        } else if trimmed.is_empty() {
            flush(&mut out, &mut text);
        } else if trimmed.starts_with("# ")
            || trimmed.starts_with("## ")
            || trimmed.starts_with("### ")
        {
            flush(&mut out, &mut text);
            out.push(Block::Heading(
                trimmed.trim_start_matches('#').trim().to_owned(),
            ));
        } else {
            if !text.is_empty() {
                text.push('\n');
            }
            if let Some(bullet) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
                text.push_str("•  ");
                text.push_str(bullet);
            } else {
                text.push_str(line);
            }
        }
    }
    // A code fence may be waiting for its final token during streaming.
    if let Some(language) = language {
        out.push(Block::Code {
            language,
            source: text,
        });
    } else {
        flush(&mut out, &mut text);
    }
    out
}

pub fn inline(text: &str) -> StyledText {
    let mut plain = String::new();
    let mut runs = Vec::new();
    let mut input = text;
    while !input.is_empty() {
        let marker = if input.starts_with("`") {
            Some("`")
        } else if input.starts_with("**") {
            Some("**")
        } else {
            None
        };
        if let Some(key) = marker {
            let tail = &input[key.len()..];
            if let Some(pos) = tail.find(key).filter(|p| *p > 0) {
                let start = plain.len();
                plain.push_str(&tail[..pos]);
                let style = if key == "`" {
                    HighlightStyle {
                        color: Some(rgb(0x9fe5d0).into()),
                        background_color: Some(rgb(0x243633).into()),
                        ..Default::default()
                    }
                } else {
                    HighlightStyle {
                        font_weight: Some(FontWeight::SEMIBOLD),
                        color: Some(rgb(0xf7f7f8).into()),
                        ..Default::default()
                    }
                };
                runs.push((start..plain.len(), style));
                input = &tail[pos + key.len()..];
                continue;
            }
        }
        let ch = input.chars().next().unwrap();
        plain.push(ch);
        input = &input[ch.len_utf8()..];
    }
    StyledText::new(plain).with_highlights(runs)
}

pub fn code(value: &str, lang: &str) -> StyledText {
    let mut highlights = Vec::new();
    let mut start = 0;
    for line in value.split_inclusive('\n') {
        let diff = matches!(lang, "diff" | "patch");
        if diff && (line.starts_with('+') || line.starts_with('-')) {
            let tint = if line.starts_with('+') {
                0x91deb4
            } else {
                0xf8979e
            };
            highlights.push((
                start..start + line.len(),
                HighlightStyle {
                    color: Some(rgb(tint).into()),
                    ..Default::default()
                },
            ));
            start += line.len();
            continue;
        }
        let mut tail = line;
        while !tail.is_empty() {
            let ch = tail.chars().next().unwrap();
            let (n, c) = if tail.starts_with("//")
                || (ch == '#' && matches!(lang, "python" | "py" | "sh" | "bash"))
            {
                (tail.len(), Some(0x86929c))
            } else if ['\'', '"', '`'].contains(&ch) {
                let mut escaped = false;
                let mut n = tail.len();
                for (i, c) in tail.char_indices().skip(1) {
                    if c == ch && !escaped {
                        n = i + c.len_utf8();
                        break;
                    }
                    escaped = c == '\\' && !escaped;
                }
                (n, Some(0xf3cb8c))
            } else if ch.is_alphanumeric() || ch == '_' {
                let n = tail
                    .find(|c: char| !c.is_alphanumeric() && c != '_')
                    .unwrap_or(tail.len());
                let color = match &tail[..n] {
                    "class" | "let" | "pub" | "fn" | "async" | "await" | "if" | "else"
                    | "const" | "mut" | "return" | "def" | "function" | "export" | "import"
                    | "use" | "from" | "for" | "match" | "impl" | "struct" | "enum" | "type"
                    | "as" | "in" | "new" | "var" | "void" => Some(0xc8adff),
                    "false" | "true" | "None" | "null" => Some(0xf5ae8d),
                    _ if ch.is_ascii_digit() => Some(0xf5ae8d),
                    _ if tail[n..].starts_with('(') => Some(0x8dd2ff),
                    _ if ch.is_uppercase() => Some(0x99dbbd),
                    _ => None,
                };
                (n, color)
            } else {
                (ch.len_utf8(), None)
            };
            if let Some(color) = c {
                let from = start + line.len() - tail.len();
                highlights.push((
                    from..from + n,
                    HighlightStyle {
                        color: Some(rgb(color).into()),
                        ..Default::default()
                    },
                ));
            }
            tail = &tail[n..];
        }
        start += line.len();
    }
    StyledText::new(value.to_owned()).with_highlights(highlights)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn open_code_fence_during_streaming() {
        assert_eq!(
            parse("Пример:\n\n```rs\n  let x=1;"),
            vec![
                Block::Text("Пример:".into()),
                Block::Code {
                    language: "rs".into(),
                    source: "  let x=1;\n".into()
                }
            ]
        );
    }
    #[test]
    fn unicode_boundaries() {
        let _ = inline("**Привет** `🚀` и незаконченная **строка.");
        let _ = code("const текст = \"🌱\"; // Привет", "js");
    }
}
