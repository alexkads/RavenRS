//! SQL text handling ported from Pi Cube: statement splitting (SQL*Plus terminators
//! included), bind placeholders, comments, validation and a small formatter.

use std::collections::HashMap;

/// A statement and where it is in the editor text (byte offsets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    pub text: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    Single,
    Double,
    LineComment,
    BlockComment,
}

/// Splits `sql` on `;` and on a line that holds only `/`, ignoring strings and comments.
pub fn split_statements(sql: &str) -> Vec<Statement> {
    let bytes = sql.as_bytes();
    let mut out = Vec::new();
    let mut mode = Mode::Normal;
    let mut start = 0usize;
    let mut i = 0usize;

    let push = |out: &mut Vec<Statement>, from: usize, to: usize| {
        let raw = &sql[from..to];
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let leading = raw.len() - raw.trim_start().len();
        out.push(Statement { text: trimmed.to_owned(), start: from + leading, end: to });
    };

    while i < bytes.len() {
        let b = bytes[i];
        let next = bytes.get(i + 1).copied();
        match mode {
            Mode::Single => {
                if b == b'\'' {
                    if next == Some(b'\'') {
                        i += 2;
                        continue;
                    }
                    mode = Mode::Normal;
                }
                i += 1;
                continue;
            }
            Mode::Double => {
                if b == b'"' {
                    if next == Some(b'"') {
                        i += 2;
                        continue;
                    }
                    mode = Mode::Normal;
                }
                i += 1;
                continue;
            }
            Mode::LineComment => {
                if b == b'\n' {
                    mode = Mode::Normal;
                }
                i += 1;
                continue;
            }
            Mode::BlockComment => {
                if b == b'*' && next == Some(b'/') {
                    mode = Mode::Normal;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            Mode::Normal => {}
        }

        match b {
            b'\'' => {
                mode = Mode::Single;
                i += 1;
            }
            b'"' => {
                mode = Mode::Double;
                i += 1;
            }
            b'-' if next == Some(b'-') => {
                mode = Mode::LineComment;
                i += 2;
            }
            b'/' if next == Some(b'*') => {
                mode = Mode::BlockComment;
                i += 2;
            }
            b';' => {
                push(&mut out, start, i);
                start = i + 1;
                i += 1;
            }
            b'/' => {
                // A line holding only "/" ends the statement, as in SQL*Plus.
                let line_start = sql[..i].rfind('\n').map_or(0, |position| position + 1);
                let before = sql[line_start..i].trim();
                let mut after = i + 1;
                while after < bytes.len() && (bytes[after] == b' ' || bytes[after] == b'\t') {
                    after += 1;
                }
                let end_of_line = after == bytes.len() || bytes[after] == b'\n' || bytes[after] == b'\r';
                if before.is_empty() && end_of_line {
                    push(&mut out, start, line_start);
                    start = after;
                    i = after;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    push(&mut out, start, sql.len());
    out
}

/// The statement containing `offset`, or the closest one before it.
pub fn statement_at(sql: &str, offset: usize) -> Option<Statement> {
    let statements = split_statements(sql);
    let offset = offset.min(sql.len());
    if let Some(found) = statements.iter().find(|s| offset >= s.start && offset <= s.end) {
        return Some(found.clone());
    }
    statements.iter().rev().find(|s| s.start <= offset).cloned().or_else(|| statements.first().cloned())
}

/// Removes trailing semicolons: the text is opened as a cursor inside a PL/SQL block.
pub fn clean_statement(sql: &str) -> String {
    sql.trim().trim_end_matches([';', ' ', '\t', '\r', '\n']).trim().to_owned()
}

/// Replaces comments with a space, preserving string literals and line breaks.
pub fn remove_comments(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        let next = bytes.get(i + 1).copied();
        match b {
            b'\'' | b'"' => {
                let quote = b;
                out.push(quote as char);
                i += 1;
                while i < bytes.len() {
                    let current = bytes[i];
                    out.push(current as char);
                    if current == quote {
                        if bytes.get(i + 1) == Some(&quote) {
                            out.push(quote as char);
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            b'-' if next == Some(b'-') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                out.push(' ');
            }
            b'/' if next == Some(b'*') => {
                i += 2;
                while i < bytes.len() && !(bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/')) {
                    if bytes[i] == b'\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
                out.push(' ');
            }
            _ => {
                // ASCII delimiters only; any other byte starts a UTF-8 character.
                let character = sql[i..].chars().next().unwrap_or('\0');
                out.push(character);
                i += character.len_utf8();
            }
        }
    }
    out
}

/// True for a SELECT (or WITH ... SELECT) that BI Publisher can open as a cursor.
pub fn validate_query(sql: &str) -> Result<(), String> {
    let cleaned = remove_comments(&clean_statement(sql));
    let trimmed = cleaned.trim().trim_start_matches('(').trim();
    if trimmed.is_empty() {
        return Err("There is no SQL to execute.".to_owned());
    }
    let upper = trimmed.to_ascii_uppercase();
    if !(upper.starts_with("SELECT") || upper.starts_with("WITH")) {
        return Err(
            "Only SELECT statements are supported (BI Publisher opens the text as a ref cursor).".to_owned()
        );
    }
    if !upper.contains("FROM") {
        return Err("The statement must contain a FROM clause.".to_owned());
    }
    Ok(())
}

/// Bind placeholders (`:name`, `$name`, `?name`) outside strings and comments.
pub fn extract_binds(sql: &str) -> Vec<String> {
    let masked = mask_literals(sql);
    let bytes = masked.as_bytes();
    let mut found = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if (b == b':' || b == b'$' || b == b'?') && is_word(bytes.get(i + 1).copied()) {
            let previous = i.checked_sub(1).map(|p| bytes[p]);
            if previous.is_none_or(|p| !is_word(Some(p))) {
                let mut end = i + 1;
                while end < bytes.len() && is_word(Some(bytes[end])) {
                    end += 1;
                }
                let bind = masked[i..end].to_owned();
                if !found.contains(&bind) {
                    found.push(bind);
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    found
}

/// Replaces binds with literals; strings are quoted and escaped, numbers stay bare.
pub fn apply_binds(sql: &str, values: &HashMap<String, String>) -> String {
    let masked = mask_literals(sql);
    let bytes = masked.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if (b == b':' || b == b'$' || b == b'?') && is_word(bytes.get(i + 1).copied()) {
            let previous = i.checked_sub(1).map(|p| bytes[p]);
            if previous.is_none_or(|p| !is_word(Some(p))) {
                let mut end = i + 1;
                while end < bytes.len() && is_word(Some(bytes[end])) {
                    end += 1;
                }
                let bind = &masked[i..end];
                if let Some(value) = values.get(bind) {
                    out.push_str(&literal(value));
                    i = end;
                    continue;
                }
            }
        }
        let character = sql[i..].chars().next().unwrap_or('\0');
        out.push(character);
        i += character.len_utf8();
    }
    out
}

fn literal(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.eq_ignore_ascii_case("null") {
        return "NULL".to_owned();
    }
    if is_number(trimmed) {
        return trimmed.to_owned();
    }
    format!("'{}'", value.replace('\'', "''"))
}

fn is_number(value: &str) -> bool {
    let rest = value.strip_prefix('-').unwrap_or(value);
    let mut dots = 0;
    let mut digits = 0;
    for character in rest.chars() {
        if character == '.' {
            dots += 1;
            if dots > 1 {
                return false;
            }
        } else if character.is_ascii_digit() {
            digits += 1;
        } else {
            return false;
        }
    }
    digits > 0
}

fn is_word(byte: Option<u8>) -> bool {
    byte.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// A copy of `sql` with strings and comments replaced by spaces.
fn mask_literals(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        let next = bytes.get(i + 1).copied();
        if b == b'\'' || b == b'"' {
            let quote = b;
            out.push(' ');
            i += 1;
            while i < bytes.len() {
                if bytes[i] == quote {
                    if bytes.get(i + 1) == Some(&quote) {
                        out.push(' ');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                out.push(if bytes[i] == b'\n' { '\n' } else { ' ' });
                i += 1;
            }
            continue;
        }
        if b == b'-' && next == Some(b'-') {
            while i < bytes.len() && bytes[i] != b'\n' {
                out.push(' ');
                i += 1;
            }
            continue;
        }
        if b == b'/' && next == Some(b'*') {
            out.push(' ');
            i += 2;
            while i < bytes.len() && !(bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/')) {
                out.push(if bytes[i] == b'\n' { '\n' } else { ' ' });
                i += 1;
            }
            out.push(' ');
            i = (i + 2).min(bytes.len());
            continue;
        }
        let character = sql[i..].chars().next().unwrap_or('\0');
        out.push(character);
        i += character.len_utf8();
    }
    out
}

const KEYWORDS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "GROUP",
    "BY",
    "ORDER",
    "HAVING",
    "UNION",
    "ALL",
    "MINUS",
    "INTERSECT",
    "JOIN",
    "INNER",
    "LEFT",
    "RIGHT",
    "FULL",
    "OUTER",
    "CROSS",
    "ON",
    "AND",
    "OR",
    "NOT",
    "NULL",
    "IS",
    "IN",
    "LIKE",
    "BETWEEN",
    "EXISTS",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "AS",
    "DISTINCT",
    "WITH",
    "CONNECT",
    "START",
    "PRIOR",
    "LEVEL",
    "ROWNUM",
    "SYSDATE",
    "DUAL",
];

fn is_keyword(word: &str) -> bool {
    let upper = word.to_ascii_uppercase();
    KEYWORDS.contains(&upper.as_str())
}

/// A cautious pretty printer: uppercase keywords and a newline before major clauses.
pub fn format_sql(sql: &str) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let mut i = 0usize;
    let bytes = sql.as_bytes();
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'\'' || b == b'"' {
            let quote = b;
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == quote {
                    if bytes.get(i + 1) == Some(&quote) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            tokens.push(sql[start..i].to_owned());
            continue;
        }
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            let start = i;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            tokens.push(sql[start..i].trim_end().to_owned());
            tokens.push("\n".to_owned());
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let start = i;
            i += 2;
            while i < bytes.len() && !(bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/')) {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            tokens.push(sql[start..i].to_owned());
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$')
            {
                i += 1;
            }
            tokens.push(sql[start..i].to_owned());
            continue;
        }
        if b.is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            tokens.push(sql[start..i].to_owned());
            continue;
        }
        let character = sql[i..].chars().next().unwrap_or('\0');
        tokens.push(character.to_string());
        i += character.len_utf8();
    }

    let mut out = String::new();
    let mut depth = 0usize;
    let mut line_start = true;
    for (position, token) in tokens.iter().enumerate() {
        let upper = token.to_ascii_uppercase();
        let previous = position.checked_sub(1).map(|p| tokens[p].to_ascii_uppercase());
        match token.as_str() {
            "\n" => {
                newline(&mut out, depth, &mut line_start);
            }
            "(" => {
                if previous.as_deref().is_some_and(is_keyword)
                    && previous.as_deref() != Some("SELECT")
                    && previous.as_deref() != Some("FROM")
                {
                    space(&mut out, line_start);
                }
                out.push('(');
                depth += 1;
                line_start = false;
            }
            ")" => {
                depth = depth.saturating_sub(1);
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push(')');
                line_start = false;
            }
            "," => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push(',');
                if depth == 0 {
                    newline(&mut out, depth, &mut line_start);
                } else {
                    out.push(' ');
                }
                line_start = false;
            }
            ";" => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push(';');
                line_start = false;
            }
            "." => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push('.');
                line_start = false;
            }
            _ if is_keyword(token) => {
                let major = [
                    "SELECT",
                    "FROM",
                    "WHERE",
                    "HAVING",
                    "UNION",
                    "MINUS",
                    "INTERSECT",
                    "JOIN",
                    "CONNECT",
                    "START",
                    "ORDER",
                    "GROUP",
                ]
                .contains(&upper.as_str());
                if major && !out.is_empty() {
                    newline(&mut out, depth, &mut line_start);
                } else {
                    space(&mut out, line_start);
                }
                out.push_str(&upper);
                line_start = false;
            }
            _ => {
                space(&mut out, line_start);
                out.push_str(token);
                line_start = false;
            }
        }
    }
    out.trim().to_owned()
}

fn newline(out: &mut String, depth: usize, line_start: &mut bool) {
    while out.ends_with(' ') || out.ends_with('\t') {
        out.pop();
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    for _ in 0..depth {
        out.push_str("  ");
    }
    *line_start = true;
}

fn space(out: &mut String, line_start: bool) {
    if !line_start && !out.ends_with(' ') && !out.ends_with('(') && !out.ends_with('\n') && !out.is_empty() {
        out.push(' ');
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn splits_statements_outside_strings_and_comments() {
        let sql = "select ';' from dual;\nselect 2 from dual -- ; ignored\n;\n/* ; */ select 3 from dual";
        let statements = split_statements(sql);
        assert_eq!(statements.len(), 3);
        assert!(statements[0].text.contains("select ';' from dual"));
        assert!(statements[1].text.contains("select 2 from dual"));
        assert!(statements[2].text.contains("select 3 from dual"));
    }

    #[test]
    fn slash_on_its_own_line_terminates() {
        let statements = split_statements("select 1 from dual\n/\nselect 2 from dual\n/");
        assert_eq!(statements.len(), 2);
        assert_eq!(statements[0].text, "select 1 from dual");
        assert_eq!(statements[1].text, "select 2 from dual");
    }

    #[test]
    fn finds_statement_at_offset() {
        let sql = "select 1 from dual;\nselect 2 from dual;";
        let found = statement_at(sql, sql.find("select 2").unwrap() + 3).unwrap();
        assert!(found.text.starts_with("select 2"));
    }

    #[test]
    fn validates_select_only() {
        assert!(validate_query("select * from per_all_people_f").is_ok());
        assert!(validate_query("with x as (select 1 a from dual) select * from x").is_ok());
        assert!(validate_query("update t set a = 1").is_err());
        assert!(validate_query("select 1").is_err());
    }

    #[test]
    fn binds_ignore_literals_and_comments() {
        let sql = "select ':notabind', :p1 from dual where x = :p2 -- :p3\n and y = :p1";
        assert_eq!(extract_binds(sql), vec![":p1", ":p2"]);
    }

    #[test]
    fn binds_quote_strings_and_leave_numbers() {
        let mut values = HashMap::new();
        values.insert(":a".to_owned(), "O'Brien".to_owned());
        values.insert(":b".to_owned(), "42".to_owned());
        values.insert(":c".to_owned(), String::new());
        let out = apply_binds("select * from t where a = :a and b = :b and c = :c", &values);
        assert_eq!(out, "select * from t where a = 'O''Brien' and b = 42 and c = ''");
    }

    #[test]
    fn comments_become_spaces() {
        let cleaned = remove_comments("select 1/*x*/from dual -- tail");
        assert_eq!(cleaned.split_whitespace().collect::<Vec<_>>().join(" "), "select 1 from dual");
        assert!(!cleaned.contains("/*") && !cleaned.contains("--"));
    }

    #[test]
    fn formatter_keeps_literals_and_breaks_clauses() {
        let out = format_sql("select 'from where' as x from dual where a = 1");
        assert!(out.starts_with("SELECT"));
        assert!(out.contains("'from where'"));
        assert!(out.to_ascii_uppercase().contains("FROM DUAL"));
        assert!(out.contains("\nWHERE"));
        assert_eq!(format_sql(&out), out);
    }

    #[test]
    fn formatter_does_not_swallow_tokens_after_a_line_comment() {
        let out = format_sql("select 1 -- keep going\nand 2 from dual");
        assert!(out.lines().any(|line| line.trim_start().starts_with("AND 2")), "{out}");
    }
}
