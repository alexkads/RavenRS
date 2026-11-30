//! The Oracle Fusion object index bundled with the app, and the FROM/JOIN scanner used by
//! completion. The index is Pi Cube's `schema.min.json` compressed to one NDJSON line per
//! object: `<OBJECT>\t<COL1,COL2,…>`.

use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

pub struct Schema {
    names: Vec<String>,
    columns: HashMap<String, Vec<String>>,
}

static SCHEMA: OnceLock<Schema> = OnceLock::new();

/// Loads the bundled index once (≈27.7k objects, 1.38M columns).
pub fn schema() -> &'static Schema {
    SCHEMA.get_or_init(load)
}

fn load() -> Schema {
    let compressed: &[u8] = include_bytes!("../resources/schema.ndjson.gz");
    let mut decoder = flate2::read::GzDecoder::new(compressed);
    let mut text = String::new();
    decoder.read_to_string(&mut text).expect("the bundled schema is valid gzip");
    let mut names = Vec::with_capacity(28_000);
    let mut columns = HashMap::with_capacity(28_000);
    for line in text.lines() {
        let Some((name, list)) = line.split_once('\t') else {
            continue;
        };
        names.push(name.to_owned());
        columns.insert(name.to_owned(), list.split(',').map(str::to_owned).collect());
    }
    names.sort();
    Schema { names, columns }
}

impl Schema {
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Columns of `table`; schema-qualified names fall back to the object part.
    pub fn columns_of(&self, table: &str) -> &[String] {
        let upper = table.to_ascii_uppercase();
        if let Some(columns) = self.columns.get(&upper) {
            return columns;
        }
        let object = upper.rsplit_once('.').map_or(upper.as_str(), |(_, object)| object);
        self.columns.get(object).map_or(&[], Vec::as_slice)
    }

    /// The canonical (upper case, unqualified) name of `word`, when it exists.
    pub fn find(&self, word: &str) -> Option<&str> {
        let upper = word.trim_matches('"').to_ascii_uppercase();
        if let Some((name, _)) = self.columns.get_key_value(&upper) {
            return Some(name.as_str());
        }
        let object = upper.rsplit_once('.').map_or(upper.as_str(), |(_, object)| object);
        self.columns.get_key_value(object).map(|(name, _)| name.as_str())
    }

    /// Object names starting with `prefix`, case-insensitively, at most `limit`.
    pub fn suggest(&self, prefix: &str, limit: usize) -> Vec<&str> {
        let upper = prefix.trim_matches('"').to_ascii_uppercase();
        self.names
            .iter()
            .filter(|name| upper.is_empty() || name.starts_with(&upper) || name.contains(&upper))
            .take(limit)
            .map(String::as_str)
            .collect()
    }
}

/// What a FROM/JOIN scan found: the tables in scope and their aliases.
#[derive(Clone, Debug, Default)]
pub struct Scope {
    /// Lower-case alias to upper-case table.
    pub aliases: HashMap<String, String>,
    /// Upper-case table names, in the order they appear.
    pub tables: Vec<String>,
}

const STOP_WORDS: &[&str] = &[
    "WHERE",
    "ON",
    "JOIN",
    "INNER",
    "LEFT",
    "RIGHT",
    "FULL",
    "OUTER",
    "CROSS",
    "GROUP",
    "ORDER",
    "HAVING",
    "UNION",
    "MINUS",
    "INTERSECT",
    "CONNECT",
    "START",
    "AND",
    "OR",
    "AS",
    "USING",
    "SET",
    "VALUES",
    "RETURNING",
    "PIVOT",
    "UNPIVOT",
    "SAMPLE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "LIMIT",
    "OFFSET",
    "FETCH",
    "FOR",
    "WITH",
];

fn is_stop(word: &str) -> bool {
    STOP_WORDS.contains(&word.to_ascii_uppercase().as_str())
}

/// Very small FROM/JOIN scanner for completion; it errs on the side of scanning too much.
pub fn scope(sql: &str) -> Scope {
    let mut scope = Scope::default();
    let tokens = tokens(sql);
    let mut i = 0usize;
    while i < tokens.len() {
        let upper = tokens[i].to_ascii_uppercase();
        if upper == "FROM" || upper == "JOIN" {
            i += 1;
            loop {
                let Some(token) = tokens.get(i) else {
                    return scope;
                };
                if token == "(" {
                    // A subquery: its own FROM is found by the outer loop.
                    break;
                }
                let table = token.trim_matches('"').to_ascii_uppercase();
                if table.is_empty() || table == "," {
                    i += 1;
                    continue;
                }
                if is_stop(&table) || table == ")" {
                    break;
                }
                if !scope.tables.contains(&table) {
                    scope.tables.push(table.clone());
                }
                i += 1;
                // Optional alias.
                if let Some(alias) = tokens.get(i) {
                    let normalized = alias.trim_matches('"').to_ascii_lowercase();
                    if !normalized.is_empty()
                        && alias != ","
                        && alias != "("
                        && alias != ")"
                        && !is_stop(alias)
                    {
                        scope.aliases.insert(normalized, table.clone());
                        i += 1;
                    }
                }
                match tokens.get(i).map(String::as_str) {
                    Some(",") => {
                        i += 1;
                        continue;
                    }
                    _ => break,
                }
            }
            continue;
        }
        i += 1;
    }
    scope
}

/// Words and the punctuation that matters for the scanner.
fn tokens(sql: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut mode = 0u8; // 0 normal, 1 single quote, 2 double quote, 4 block comment
    let bytes = sql.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        match mode {
            1 => {
                if b == b'\'' {
                    mode = 0;
                }
                i += 1;
                continue;
            }
            2 => {
                if b == b'"' {
                    mode = 0;
                } else {
                    current.push(b as char);
                }
                i += 1;
                continue;
            }
            4 => {
                if b == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    mode = 0;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            _ => {}
        }
        if b == b'\'' {
            mode = 1;
            i += 1;
            continue;
        }
        if b == b'"' {
            mode = 2;
            current.push(b as char);
            i += 1;
            continue;
        }
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            mode = 4;
            i += 2;
            continue;
        }
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || b == b'.' || b == b'#' {
            current.push(b as char);
            i += 1;
            continue;
        }
        if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
        if b == b',' || b == b'(' || b == b')' {
            tokens.push((b as char).to_string());
        }
        i += 1;
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_the_bundled_index() {
        let schema = schema();
        assert!(schema.len() > 20_000, "expected the Fusion index, got {}", schema.len());
        assert!(schema.columns_of("per_all_people_f").iter().any(|column| column == "PERSON_ID"));
        assert_eq!(schema.find("per_all_people_f"), Some("PER_ALL_PEOPLE_F"));
    }

    #[test]
    fn suggests_by_prefix() {
        let suggestions = schema().suggest("per_all_people", 5);
        assert!(suggestions.contains(&"PER_ALL_PEOPLE_F"));
    }

    #[test]
    fn scans_tables_and_aliases() {
        let scope = scope(
            "select p.person_id from per_all_people_f p join per_person_names_f n on n.person_id = p.person_id where p.x = 1",
        );
        assert_eq!(scope.tables, vec!["PER_ALL_PEOPLE_F", "PER_PERSON_NAMES_F"]);
        assert_eq!(scope.aliases.get("p").map(String::as_str), Some("PER_ALL_PEOPLE_F"));
        assert_eq!(scope.aliases.get("n").map(String::as_str), Some("PER_PERSON_NAMES_F"));
    }

    #[test]
    fn scans_comma_lists_behind_from() {
        let scope = scope("select * from gl_ledgers l, hr_organization_units o where l.x = o.y");
        assert_eq!(scope.tables, vec!["GL_LEDGERS", "HR_ORGANIZATION_UNITS"]);
        assert!(scope.aliases.contains_key("o"));
    }
}
