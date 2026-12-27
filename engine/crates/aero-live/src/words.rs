//! Splits what an agent wrote into commands and words.

/// Shells like `shape='box 1 2 1'` better. Here it becomes `shape="box 1 2 1"`, and an apostrophe stays one.
pub fn quotes(text: &str) -> String {
    let (mut out, mut quoted, mut before) = (String::with_capacity(text.len()), false, ' ');
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        if c == '\'' && !quoted && (before.is_whitespace() || "={;".contains(before)) {
            let line = rest.split('\n').next().unwrap_or("");
            let is_end = |at: &usize| line[at + 1..].chars().next().is_none_or(|c| c.is_whitespace() || ";}".contains(c));
            if let Some(end) = line.match_indices('\'').map(|(at, _)| at).find(is_end) {
                out += &format!("\"{}\"", line[..end].replace('\\', "\\\\").replace('"', "\\\""));
                (rest, before) = (&rest[end + 1..], '"');
                continue;
            }
        }
        if c == '"' && before != '\\' {
            quoted = !quoted;
        }
        out.push(c);
        before = c;
    }
    out
}

/// Commands end with a line or with `;`, but not inside quotes or braces.
pub fn commands(text: &str) -> Vec<String> {
    let (mut out, mut now) = (Vec::new(), String::new());
    let (mut quoted, mut depth) = (false, 0u32);
    for c in quotes(text).chars() {
        // A note goes on to the end of its line, whatever it says.
        if c != '\n' && depth == 0 && !quoted && (c == '#' && now.trim().is_empty() || now.starts_with('#')) {
            now.clear();
            now.push('#');
            continue;
        }
        match c {
            '"' => quoted = !quoted,
            '{' if !quoted => depth += 1,
            '}' if !quoted => depth = depth.saturating_sub(1),
            _ => {}
        }
        if (c == '\n' || c == ';') && !quoted && depth == 0 {
            out.push(std::mem::take(&mut now));
        } else {
            now.push(c);
        }
    }
    out.push(now);
    out.iter().map(|c| c.trim()).filter(|c| !c.is_empty() && !c.starts_with('#')).map(str::to_string).collect()
}

/// Words are parted by spaces. Quotes keep spaces, `\"` is a quote, and a part in braces is one word.
pub fn words(command: &str) -> Vec<String> {
    let (mut out, mut now, mut any) = (Vec::new(), String::new(), false);
    let (mut quoted, mut depth) = (false, 0u32);
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted && matches!(chars.peek(), Some('"' | '\\' | 'n')) => match chars.next() {
                Some('n') => now.push('\n'),
                Some(other) => now.push(other),
                None => {}
            },
            '"' if depth == 0 => {
                quoted = !quoted;
                any = true;
            }
            '{' if !quoted && depth == 0 => {
                depth = 1;
                any = true;
            }
            '}' if !quoted && depth == 1 => depth = 0,
            _ => {
                match c {
                    '"' => quoted = !quoted,
                    '{' if !quoted => depth += 1,
                    '}' if !quoted => depth = depth.saturating_sub(1),
                    _ => {}
                }
                if c.is_whitespace() && !quoted && depth == 0 {
                    if any || !now.is_empty() {
                        out.push(std::mem::take(&mut now));
                    }
                    any = false;
                } else {
                    now.push(c);
                }
            }
        }
    }
    if any || !now.is_empty() {
        out.push(now);
    }
    out
}

/// `crate*` and `*-2`. Fast even with many stars.
pub fn matches(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.as_bytes(), name.as_bytes());
    let (mut i, mut j, mut star, mut from) = (0, 0, None, 0);
    while j < n.len() {
        if i < p.len() && p[i] == b'*' {
            star = Some(i);
            from = j;
            i += 1;
        } else if i < p.len() && p[i] == n[j] {
            i += 1;
            j += 1;
        } else if let Some(s) = star {
            from += 1;
            i = s + 1;
            j = from;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == b'*')
}

/// A length in the engine's ticks: `2s`, `0.5s`, `30t`, or a plain number of ticks.
pub fn ticks(word: &str) -> Option<u32> {
    let count = match word.strip_suffix('s') {
        Some(seconds) => seconds.parse::<f32>().ok()? * 60.0,
        None => word.trim_end_matches('t').parse::<u32>().ok()? as f32,
    };
    // A bad number becomes no length at all, not an endless one.
    if (0.0..=36000.0).contains(&count) { Some(count.round() as u32) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_quotes_hold_words_together() {
        assert_eq!(quotes("add a model='box 1; 2' b.c='x' text=\"it's 'so'\" don't"), "add a model=\"box 1; 2\" b.c=\"x\" text=\"it's 'so'\" don't");
        assert_eq!(words(&commands("say 'a \"b\" c'; ls")[0]), ["say", "a \"b\" c"]);
    }

    #[test]
    fn notes_may_say_anything() {
        let text = "# first; set a.b 1 \"{\nadd x; # why; not\n  add y label text=\"a; # b\"; add z tint=#fff";
        assert_eq!(commands(text), ["add x", "add y label text=\"a; # b\"", "add z tint=#fff"]);
    }
}
