//! General purpose helpers (string handling, time, path expansion).

use anyhow::bail;
use anyhow::Result;

/// Format a timestamp the same way the Go version does: `YYYY-MM-DD HH:MM:SS.nnnnnnnnn`.
pub fn now_string() -> String {
    let now = chrono::Local::now();
    format!(
        "{}.{:09}",
        now.format("%Y-%m-%d %H:%M:%S"),
        now.timestamp_subsec_nanos()
    )
}

/// Parse a timestamp produced by [`now_string`].
pub fn parse_recorded(s: &str) -> Option<chrono::NaiveDateTime> {
    let (base, _) = s.split_once('.').unwrap_or((s, ""));
    chrono::NaiveDateTime::parse_from_str(base, "%Y-%m-%d %H:%M:%S").ok()
}

/// Remove NUL bytes (the only char that used to crash the fuzzy matcher).
pub fn sanitize_chars(s: &str) -> String {
    s.replace('\0', "")
}

/// Remove non-printable characters (used as the fuzzy matching target).
pub fn strip_nonprintable(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .collect()
}

/// Collapse a run of spaces the same way the Go version does
/// (a single left-to-right pass over non-overlapping pairs).
fn collapse_double_spaces(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        if i + 1 < chars.len() && chars[i] == ' ' && chars[i + 1] == ' ' {
            out.push(' ');
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Shorten an entry for list display: newlines become literal `\n`,
/// tabs become spaces, double spaces collapse, and the result is
/// truncated to `max` chars with a `...` suffix.
pub fn shorten(s: &str, max: usize) -> String {
    let mut sl: String = s.replace('\n', "\\n").replace('\t', " ");
    sl = sl.trim().to_string();
    // Note: the length check is done on the uncollapsed string, matching Go.
    if sl.chars().count() <= max {
        return collapse_double_spaces(&sl);
    }
    let cut: String = sl.chars().take(max.saturating_sub(3)).collect();
    format!("{}...", collapse_double_spaces(&cut))
}

/// Go's `GetImgIdentifier`: the byte-length identifier of an image item.
/// The item value is `<imgIcon> <byteLength>-<timestamp>.png` (Go's
/// `imgNameRegEx`), and the leading number identifies the image for
/// dedupe. Returns `""` when the value carries no well-formed identifier.
pub fn img_identifier(value: &str) -> String {
    let file_name = match value.split_once(' ') {
        Some((_, rest)) => rest,
        None => return String::new(),
    };
    let (num, rest) = match file_name.split_once('-') {
        Some((a, b)) => (a, b),
        None => return String::new(),
    };
    let (digits, ext) = match rest.rsplit_once('.') {
        Some((d, e)) => (d, e),
        None => return String::new(),
    };
    let ok = !num.is_empty()
        && !digits.is_empty()
        && ext == "png"
        && num.len() <= 10
        && digits.len() <= 10
        && num.bytes().all(|b| b.is_ascii_digit())
        && digits.bytes().all(|b| b.is_ascii_digit());
    if ok {
        num.to_string()
    } else {
        String::new()
    }
}

/// Parse a duration like Go's `time.ParseDuration`:
/// "5m", "30s", "1h30m", "45" (bare number = seconds).
pub fn parse_duration(s: &str) -> Result<u64> {
    let s = s.trim();
    if s.is_empty() {
        bail!("invalid duration");
    }
    let mut secs: u64 = 0;
    let mut rest = s;
    let mut any = false;
    while !rest.is_empty() {
        let nlen = rest
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .count();
        if nlen == 0 {
            bail!("invalid duration: {s}");
        }
        let num: u64 = rest[..nlen].parse()?;
        any = true;
        rest = &rest[nlen..];
        if rest.is_empty() {
            secs += num; // bare number = seconds
            break;
        }
        let unit = rest.chars().next().unwrap();
        rest = &rest[1..];
        match unit {
            's' => secs += num,
            'm' => secs += num * 60,
            'h' => secs += num * 3600,
            'd' => secs += num * 86_400,
            _ => bail!("invalid duration: {s}"),
        }
    }
    if !any || secs == 0 {
        bail!("invalid duration: {s}");
    }
    Ok(secs)
}

/// Expand `$VAR` / `${VAR}` environment references.
pub fn expand_env(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('$') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        if let Some(name) = after.strip_prefix('{') {
            if let Some(end) = name.find('}') {
                let var = &name[..end];
                out.push_str(&std::env::var(var).unwrap_or_default());
                rest = &name[end + 1..];
                continue;
            }
        } else {
            let name: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                out.push_str(&std::env::var(&name).unwrap_or_default());
                rest = &after[name.len()..];
                continue;
            }
        }
        out.push('$');
        rest = &rest[1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_duration() {
        assert_eq!(parse_duration("45").unwrap(), 45);
        assert_eq!(parse_duration("30s").unwrap(), 30);
        assert_eq!(parse_duration("5m").unwrap(), 300);
        assert_eq!(parse_duration("1h30m").unwrap(), 5400);
        assert!(parse_duration("0").is_err());
        assert!(parse_duration("abc").is_err());
    }

    #[test]
    fn test_img_identifier() {
        assert_eq!(img_identifier("📷 12345-987654321.png"), "12345");
        assert_eq!(img_identifier("📷 1-1.png"), "1");
        // No space, no match.
        assert_eq!(img_identifier("12345-987654321.png"), "");
        assert_eq!(img_identifier("📷 12345.png"), "");
        assert_eq!(img_identifier("📷 12345-987654321.jpeg"), "");
        assert_eq!(img_identifier("📷 -987654321.png"), "");
        assert_eq!(img_identifier("📷 12345-.png"), "");
        assert_eq!(img_identifier("📷 12345-98765432111.png"), ""); // >10 digits
        assert_eq!(img_identifier("📷"), "");
    }

    #[test]
    fn test_shorten() {
        assert_eq!(shorten("hello", 65), "hello");
        assert_eq!(shorten("a  b", 65), "a b");
        let long = shorten("a".repeat(100).as_str(), 10);
        assert_eq!(long.chars().count(), 10);
        assert!(long.ends_with("..."));
    }
}
