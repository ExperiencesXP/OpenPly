//! Reading one PGN tag pair. The importer and the local-only guard share it, so the guard
//! recognises a header exactly where the importer does.

/// The tag pair at the start of `text` (`[Name "value"]`, the closing `]` optional, `\"` and `\\`
/// unescaped) and the number of bytes it spans, closing `]` included. `text` is one line.
pub fn parse_tag_pair(text: &str) -> Option<((String, String), usize)> {
    let rest = text.strip_prefix('[')?.trim_start();
    let name_end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    if name_end == 0 {
        return None;
    }
    let name = rest[..name_end].to_string();
    let quoted = rest[name_end..].trim_start().strip_prefix('"')?;
    let mut chars = quoted.char_indices();
    let mut value = String::new();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => {
                let after = quoted[at + 1..].trim_start();
                let tail = after.strip_prefix(']').unwrap_or(after);
                return Some(((name, value), text.len() - tail.len()));
            }
            '\\' => match chars.next() {
                Some((_, escaped @ ('"' | '\\'))) => value.push(escaped),
                Some((_, other)) => {
                    value.push('\\');
                    value.push(other);
                }
                None => value.push('\\'),
            },
            other => value.push(other),
        }
    }
    None
}
