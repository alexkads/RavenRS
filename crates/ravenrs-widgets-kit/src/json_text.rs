//! JSON as a person writes it: where a text stops being JSON, counted in characters, and the line
//! and column of a character. The code editor marks the place and the parameter form says it
//! under its field, so both point at the same one.

/// The line and the column of the character `at` of `text`, both from 1: what an editor's
/// status line shows. `at` counts characters, as the caret of a text field does.
pub fn line_and_column(text: &str, at: usize) -> (usize, usize) {
    let (mut line, mut column) = (1, 1);
    for c in text.chars().take(at) {
        if c == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

/// What may come next in JSON.
#[derive(Clone, Copy, PartialEq, Eq)]
enum JsonNext {
    Value,
    /// A value, or the end of the list that just opened.
    FirstValue,
    Key,
    /// A key, or the end of the object that just opened.
    FirstKey,
    Colon,
    CommaOrEnd,
    Nothing,
}

/// Where `text` stops being JSON, as the char indices of what is wrong; `None` when it is JSON,
/// and while nothing is written. A text that ends too soon is wrong at its end.
pub fn json_error(text: &str) -> Option<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let blank = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r');
    let end = chars.iter().rposition(|c| !blank(*c))? + 1;
    // The closing of each list and object still open.
    let mut open: Vec<char> = Vec::new();
    let mut next = JsonNext::Value;
    let mut i = 0;
    while i < end {
        let c = chars[i];
        if blank(c) {
            i += 1;
            continue;
        }
        let value = matches!(next, JsonNext::Value | JsonNext::FirstValue);
        let key = matches!(next, JsonNext::Key | JsonNext::FirstKey);
        let wrong = Some((i, i + 1));
        match c {
            '"' if value || key => match json_string_end(&chars, i) {
                Ok(after) => i = after,
                Err(problem) => return Some(problem),
            },
            '{' if value => {
                open.push('}');
                next = JsonNext::FirstKey;
                i += 1;
                continue;
            }
            '[' if value => {
                open.push(']');
                next = JsonNext::FirstValue;
                i += 1;
                continue;
            }
            '}' | ']' => {
                let closes = matches!(next, JsonNext::CommaOrEnd | JsonNext::FirstKey | JsonNext::FirstValue);
                if !closes || open.last() != Some(&c) {
                    return wrong;
                }
                open.pop();
                i += 1;
            }
            ',' if next == JsonNext::CommaOrEnd => {
                next = if open.last() == Some(&'}') { JsonNext::Key } else { JsonNext::Value };
                i += 1;
                continue;
            }
            ':' if next == JsonNext::Colon => {
                next = JsonNext::Value;
                i += 1;
                continue;
            }
            '"' | '{' | '[' | ',' | ':' => return wrong,
            _ => {
                let length = chars[i..end]
                    .iter()
                    .take_while(|c| !blank(**c) && !matches!(**c, '"' | '{' | '}' | '[' | ']' | ',' | ':'))
                    .count();
                let word: String = chars[i..i + length].iter().collect();
                let known = matches!(word.as_str(), "true" | "false" | "null") || is_json_number(&word);
                if !(value && known) {
                    return Some((i, i + length));
                }
                i += length;
            }
        }
        // Past a key, or past a whole value.
        next = if key && c == '"' {
            JsonNext::Colon
        } else if open.is_empty() {
            JsonNext::Nothing
        } else {
            JsonNext::CommaOrEnd
        };
    }
    (next != JsonNext::Nothing).then_some((end, end + 1))
}

/// The index after the JSON string that opens at `from`, or where it goes wrong.
fn json_string_end(chars: &[char], from: usize) -> Result<usize, (usize, usize)> {
    let mut i = from + 1;
    while let Some(&c) = chars.get(i) {
        match c {
            '"' => return Ok(i + 1),
            '\\' => match chars.get(i + 1) {
                Some('"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't') => i += 2,
                Some('u')
                    if chars.get(i + 2..i + 6).is_some_and(|hex| hex.iter().all(char::is_ascii_hexdigit)) =>
                {
                    i += 6;
                }
                _ => return Err((i, i + 2)),
            },
            // Not closed on its line.
            '\n' | '\r' => break,
            c if c < ' ' => return Err((i, i + 1)),
            _ => i += 1,
        }
    }
    Err((from, i))
}

/// Whether `word` is a number as JSON writes it: no `+` before it, no zeros before it, and a
/// digit on both sides of the point.
fn is_json_number(word: &str) -> bool {
    let word = word.strip_prefix('-').unwrap_or(word);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (amount, power) = match word.split_once(['e', 'E']) {
        Some((amount, power)) => (amount, Some(power)),
        None => (word, None),
    };
    let (whole, part) = match amount.split_once('.') {
        Some((whole, part)) => (whole, Some(part)),
        None => (amount, None),
    };
    digits(whole)
        && (whole == "0" || !whole.starts_with('0'))
        && part.is_none_or(digits)
        && power.is_none_or(|power| digits(power.strip_prefix(['+', '-']).unwrap_or(power)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_json_here_when_it_is_json_to_the_reader() {
        for text in [
            "null",
            " true ",
            "-0.5e+3",
            "\"a\\u00e7\\n\"",
            "[]",
            "{ }",
            "[1, [2], {\"a\": {\"b\": null}}]",
            "{\"a\": 1, \"b\": [\"c\", false]}\n",
            "tru",
            "01",
            "1.",
            "+1",
            "'a'",
            "\"a",
            "\"\\x\"",
            "[1, 2",
            "[1, 2,]",
            "[1 2]",
            "{\"a\" 1}",
            "{\"a\": }",
            "{\"a\": 1,}",
            "{a: 1}",
            "[1]]",
            "1 2",
        ] {
            let read = serde_json::from_str::<serde_json::Value>(text);
            assert_eq!(json_error(text).is_none(), read.is_ok(), "{text}: {read:?}");
        }
    }

    #[test]
    fn what_is_wrong_is_found_by_its_character_and_its_line() {
        let text = "{\n  \"ação\": tru\n}";
        let (from, to) = json_error(text).expect("tru is not a value");
        assert_eq!(text.chars().skip(from).take(to - from).collect::<String>(), "tru");
        assert_eq!(line_and_column(text, from), (2, 11));
        assert_eq!(json_error("[1, 2\n"), Some((5, 6)), "a text that ends too soon is wrong at its end");
        assert_eq!(json_error(" \n"), None, "nothing written is not wrong");
    }
}
