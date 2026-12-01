//! Completion, hover text and exporting what the grid shows.

use ravenrs::prelude::*;

use crate::schema;

pub fn char_to_byte(text: &str, char_index: usize) -> usize {
    text.char_indices().nth(char_index).map_or(text.len(), |(index, _)| index)
}

pub fn word_before(text: &str, index: usize) -> (usize, String) {
    let chars: Vec<char> = text.chars().collect();
    let mut start = index.min(chars.len());
    while start > 0 && !chars[start - 1].is_alphanumeric() && chars[start - 1] != '_' {
        start -= 1;
    }
    let mut begin = start;
    while begin > 0 && (chars[begin - 1].is_alphanumeric() || chars[begin - 1] == '_') {
        begin -= 1;
    }
    (begin, chars[begin..start].iter().collect())
}

pub fn completions_for(text: &str, index: usize) -> Vec<CodeCompletion> {
    let schema = schema::schema();
    let (start, word) = word_before(text, index);
    let before_word: String = text.chars().take(start).collect();
    let qualified = before_word.ends_with('.');
    let mut items: Vec<CodeCompletion> = Vec::new();

    if qualified {
        let qualifier = {
            let trimmed = before_word.trim_end_matches('.');
            let (_, name) = word_before(trimmed, trimmed.chars().count());
            name
        };
        let scope = schema::scope(text);
        let table = scope
            .aliases
            .get(&qualifier.to_ascii_lowercase())
            .cloned()
            .or_else(|| schema.find(&qualifier).map(str::to_owned));
        if let Some(table) = table {
            for column in schema.columns_of(&table).iter().take(300) {
                items.push(CodeCompletion::new(column.clone()).detail(table.clone()));
            }
        }
        return items;
    }

    let scope = schema::scope(text);
    for table in &scope.tables {
        for column in schema.columns_of(table).iter().take(120) {
            if !word.is_empty() && !column.to_ascii_uppercase().starts_with(&word.to_ascii_uppercase()) {
                continue;
            }
            items.push(CodeCompletion::new(column.clone()).detail(table.clone()));
            if items.len() > 400 {
                return items;
            }
        }
    }
    for name in schema.suggest(&word, 200) {
        items.push(CodeCompletion::new(name.to_owned()).detail("Fusion object".to_owned()));
    }
    for keyword in [
        "SELECT",
        "FROM",
        "WHERE",
        "GROUP BY",
        "ORDER BY",
        "HAVING",
        "JOIN",
        "LEFT JOIN",
        "AND",
        "OR",
        "NVL",
        "DECODE",
        "TO_CHAR",
        "ROWNUM",
        "SYSDATE",
    ] {
        if word.is_empty() || keyword.starts_with(&word.to_ascii_uppercase()) {
            items.push(CodeCompletion::new(keyword));
        }
    }
    items
}

pub fn hover_text(text: &str, index: usize) -> Option<String> {
    let (_, word) = word_before(text, index + 1);
    if word.is_empty() {
        return None;
    }
    let schema = schema::schema();
    let table = schema.find(&word)?;
    let columns = schema.columns_of(table);
    let shown: Vec<&str> = columns.iter().take(40).map(String::as_str).collect();
    Some(format!(
        "{table} — {} columns\n{}{}",
        columns.len(),
        shown.join(", "),
        if columns.len() > shown.len() { " …" } else { "" }
    ))
}

/// One-based line and column of a caret that counts characters.
pub fn line_and_column(text: &str, caret: usize) -> (usize, usize) {
    let byte = char_to_byte(text, caret);
    let before = &text[..byte];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(1, |line| line.chars().count() + 1);
    (line, column)
}

/// Turns a query result into the grid's columns and rows: numeric columns are right
/// aligned, status-like values become pills, and empty cells read as `(null)`.
pub fn build_grid(result: &crate::oracle::SqlResult) -> (Vec<GridColumn>, Vec<Vec<Value>>) {
    let sample = result.rows.len().min(80);
    let mut numeric = Vec::with_capacity(result.columns.len());
    for index in 0..result.columns.len() {
        let mut seen = 0usize;
        let mut numbers = 0usize;
        for row in result.rows.iter().take(sample) {
            let Some(value) = row.get(index) else {
                continue;
            };
            if value.trim().is_empty() {
                continue;
            }
            seen += 1;
            if is_number(value).is_some() {
                numbers += 1;
            }
        }
        numeric.push(seen > 0 && numbers == seen);
    }

    let columns: Vec<GridColumn> = result
        .columns
        .iter()
        .enumerate()
        .map(|(index, name)| {
            if numeric[index] {
                GridColumn::number(name.clone()).width(140.0)
            } else {
                GridColumn::text(name.clone()).width(180.0).template(cell)
            }
        })
        .collect();

    let rows: Vec<Vec<Value>> = result
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .enumerate()
                .map(|(index, value)| {
                    if numeric.get(index).copied().unwrap_or(false) {
                        is_number(value).map_or(Value::Empty, Value::Number)
                    } else if value.is_empty() {
                        Value::Empty
                    } else {
                        Value::Text(value.clone())
                    }
                })
                .collect()
        })
        .collect();
    (columns, rows)
}

fn is_number(value: &str) -> Option<f64> {
    let cleaned = value.trim().replace(' ', "");
    let cleaned = if cleaned.contains(',') { cleaned.replace(',', "") } else { cleaned };
    cleaned.parse::<f64>().ok().filter(|number| number.is_finite())
}

/// What a status-like value means, for the color of its pill.
fn status_tone(value: &str) -> Option<Tone> {
    let upper = value.trim().to_ascii_uppercase();
    match upper.as_str() {
        "APPROVED" | "PAID" | "COMPLETE" | "COMPLETED" | "ACTIVE" | "OK" | "SUCCESS" => Some(Tone::Success),
        "NEEDS REAPPROVAL" | "PENDING" | "REQUIRED" | "HOLD" | "WAITING" | "IN PROCESS" => {
            Some(Tone::Warning)
        }
        "CANCELLED" | "CANCELED" | "REJECTED" | "ERROR" | "FAILED" => Some(Tone::Danger),
        _ => None,
    }
}

fn cell(value: &Value) -> AnyView {
    match value {
        Value::Text(text) if let Some(tone) = status_tone(text) => {
            Box::new(Badge::new(text.clone()).tone(tone))
        }
        Value::Text(text) if text.is_empty() => null_cell(),
        Value::Text(text) => Box::new(Text::new(text.clone()).style(TextStyle::Body)),
        Value::Number(number) => Box::new(Text::new(format!("{number}")).style(TextStyle::Body)),
        Value::Empty => null_cell(),
        _ => Box::new(Text::new(String::new())),
    }
}

fn null_cell() -> AnyView {
    Box::new(Text::new("(null)").style(TextStyle::Caption).foreground(Semantic::InkMuted))
}

/// The first words of a statement, for one-line lists.
pub fn short(sql: &str, limit: usize) -> String {
    let line = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > limit {
        let cut: String = line.chars().take(limit.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        line
    }
}
