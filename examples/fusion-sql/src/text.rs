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

/// Writes what the grid's Export menu produced, after asking where.
pub fn export_grid(format: GridExportFormat, table: GridTable) {
    let Ok(file) = ravenrs_grid_export::export(&table, format, None) else {
        return;
    };
    let extension = match format {
        GridExportFormat::Csv => "csv",
        GridExportFormat::Xlsx => "xlsx",
        GridExportFormat::Pdf => "pdf",
        _ => "dat",
    };
    let Some(path) = ravenrs::native::SaveDialog::new(&file.name)
        .title("Export results")
        .filter("File", &[extension])
        .ask()
    else {
        return;
    };
    let _ = std::fs::write(path, file.bytes);
}
