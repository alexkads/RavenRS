//! The YAML of an `azure-pipelines.yml`, as a tree where every part knows its line.
//!
//! Only what Azure Pipelines takes is read: one document, keys that are texts, no anchors or
//! aliases, no key twice. Anything else, and a text that nests too deep or is too big, is a
//! [`Problem`] with its line, never a panic.

use std::sync::Arc;

use granit_parser::{Event, Parser, ScalarStyle};

/// How deep the YAML may nest.
const MAX_DEPTH: usize = 100;
/// The longest text read: 2 MB.
const MAX_BYTES: usize = 2 * 1024 * 1024;

/// A place in a template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inside {
    /// The file, from the root of the repository.
    pub file: String,
    /// The line, from 1.
    pub line: usize,
    /// The column, from 1.
    pub column: usize,
}

/// Where a part is: always a place of the main file, and the one in the template it came from, when
/// it came from one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct At {
    /// The line of the main file, from 1. Of a part that came from a template, the one of the
    /// `template` that brought it.
    pub line: usize,
    /// The column, from 1.
    pub column: usize,
    /// The place in the template.
    pub inside: Option<Arc<Inside>>,
}

impl At {
    /// This place, read in the template `file`, as brought by `by`.
    pub fn brought(&self, by: &Self, file: &str) -> Self {
        let inside = Inside { file: file.to_owned(), line: self.line, column: self.column };
        Self { line: by.line, column: by.column, inside: Some(Arc::new(inside)) }
    }
}

/// What is wrong, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Where it is.
    pub at: At,
    /// The part.
    pub what: String,
    /// Why it does not go on.
    pub why: String,
}

impl Problem {
    /// The problem `why` with `what`, at `at`.
    pub fn new(at: &At, what: impl Into<String>, why: impl Into<String>) -> Self {
        Self { at: at.clone(), what: what.into(), why: why.into() }
    }
}

/// A key of a map, with its value.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The key, as written.
    pub key: String,
    /// Where the key is.
    pub at: At,
    /// Its value.
    pub value: Node,
}

/// What a [`Node`] holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A text, `plain` when it was written without quotes.
    Scalar {
        /// The text.
        text: String,
        /// Whether it had no quotes, and so may be a number, a boolean or nothing.
        plain: bool,
    },
    /// A list.
    List(Vec<Node>),
    /// A map, in the order written.
    Map(Vec<Entry>),
}

/// A part of the YAML.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Where it starts.
    pub at: At,
    /// What it holds.
    pub kind: Kind,
}

impl Node {
    /// How many parts it has, how deep they go, and how many bytes its texts and keys take.
    pub fn measure(&self) -> (usize, usize, usize) {
        let inner: Vec<(usize, &Self)> = match &self.kind {
            Kind::Scalar { text, .. } => return (1, 1, text.len()),
            Kind::List(items) => items.iter().map(|item| (0, item)).collect(),
            Kind::Map(entries) => entries.iter().map(|entry| (entry.key.len(), &entry.value)).collect(),
        };
        inner.into_iter().fold((1, 1, 0), |(parts, depth, bytes), (key, node)| {
            let (more, deep, long) = node.measure();
            (parts + more, depth.max(deep + 1), bytes + key + long)
        })
    }

    /// The text `text` at `at`, as if written in quotes.
    pub fn text_at(at: &At, text: impl Into<String>) -> Self {
        Self { at: at.clone(), kind: Kind::Scalar { text: text.into(), plain: false } }
    }

    /// The map of `entries` at `at`.
    pub fn map_at(at: &At, entries: Vec<Entry>) -> Self {
        Self { at: at.clone(), kind: Kind::Map(entries) }
    }

    /// The text, when it is one.
    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            Kind::Scalar { text, .. } => Some(text),
            _ => None,
        }
    }

    /// The items, when it is a list.
    pub fn list(&self) -> Option<&[Self]> {
        match &self.kind {
            Kind::List(items) => Some(items),
            _ => None,
        }
    }

    /// The entries, when it is a map.
    pub fn map(&self) -> Option<&[Entry]> {
        match &self.kind {
            Kind::Map(entries) => Some(entries),
            _ => None,
        }
    }

    /// The value of `key`, when it is a map that has it.
    pub fn get(&self, key: &str) -> Option<&Self> {
        self.map()?.iter().find(|entry| entry.key == key).map(|entry| &entry.value)
    }

    /// Whether it says nothing: a key with no value, `null` or `~`.
    pub fn is_empty(&self) -> bool {
        matches!(&self.kind, Kind::Scalar { text, plain: true } if matches!(text.as_str(), "" | "~" | "null"))
    }

    /// What it is, to say in an error.
    pub fn word(&self) -> &'static str {
        match self.kind {
            Kind::Scalar { .. } => "um texto",
            Kind::List(_) => "uma lista",
            Kind::Map(_) => "uma tabela",
        }
    }

    /// The same part, read in the template `file` that `by` brought.
    pub fn brought(mut self, by: &At, file: &str) -> Self {
        self.move_to(by, file);
        self
    }

    fn move_to(&mut self, by: &At, file: &str) {
        self.at = self.at.brought(by, file);
        match &mut self.kind {
            Kind::Scalar { .. } => {}
            Kind::List(items) => items.iter_mut().for_each(|item| item.move_to(by, file)),
            Kind::Map(entries) => {
                for entry in entries {
                    entry.at = entry.at.brought(by, file);
                    entry.value.move_to(by, file);
                }
            }
        }
    }
}

/// Whether `key` is one of the directives of Azure, which may be written more than once.
pub fn is_directive(key: &str) -> bool {
    key.trim_start().starts_with("${{")
}

/// A list or a map still open.
enum Open {
    List(At, Vec<Node>),
    Map(At, Vec<Entry>, Option<(String, At)>),
}

/// The tree of `text`.
pub fn parse(text: &str) -> Result<Node, Problem> {
    let start = At { line: 1, column: 1, inside: None };
    if text.len() > MAX_BYTES {
        return Err(Problem::new(&start, "o arquivo", "passa de 2 MB"));
    }
    // A file saved on Windows may start with the mark of UTF-8.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let options = granit_parser::options! { emit_comments: false };
    let mut open: Vec<Open> = Vec::new();
    let mut root = None;
    let mut documents = 0usize;
    for event in Parser::new_from_str_with_options(text, options) {
        let (event, span) = event.map_err(|e| {
            let at = At { line: e.marker().line().max(1), column: e.marker().col() + 1, inside: None };
            Problem::new(&at, "o YAML", format!("não é válido: {}", e.info()))
        })?;
        let at = At { line: span.start.line().max(1), column: span.start.col() + 1, inside: None };
        let anchored = |anchor: usize| {
            if anchor == 0 {
                Ok(())
            } else {
                Err(Problem::new(&at, "uma âncora (&)", "o Azure Pipelines não aceita"))
            }
        };
        let node = match event {
            Event::DocumentStart(..) => {
                documents += 1;
                if documents > 1 {
                    return Err(Problem::new(
                        &at,
                        "um segundo documento (---)",
                        "o arquivo tem um pipeline só",
                    ));
                }
                continue;
            }
            Event::Alias(_) => {
                return Err(Problem::new(&at, "uma referência (*)", "o Azure Pipelines não aceita"));
            }
            Event::Scalar(text, style, anchor, _) => {
                anchored(anchor)?;
                let plain = style == ScalarStyle::Plain;
                Node { at, kind: Kind::Scalar { text: text.into_owned(), plain } }
            }
            Event::SequenceStart(_, anchor, _) | Event::MappingStart(_, anchor, _) if anchor != 0 => {
                anchored(anchor)?;
                continue;
            }
            Event::SequenceStart(..) | Event::MappingStart(..) => {
                if open.len() >= MAX_DEPTH {
                    return Err(Problem::new(&at, "o YAML", format!("passa de {MAX_DEPTH} níveis")));
                }
                open.push(match event {
                    Event::SequenceStart(..) => Open::List(at, Vec::new()),
                    _ => Open::Map(at, Vec::new(), None),
                });
                continue;
            }
            Event::SequenceEnd | Event::MappingEnd => match open.pop() {
                Some(Open::List(at, items)) => Node { at, kind: Kind::List(items) },
                Some(Open::Map(at, entries, _)) => Node { at, kind: Kind::Map(entries) },
                None => continue,
            },
            _ => continue,
        };
        match open.last_mut() {
            None => root = Some(node),
            Some(Open::List(_, items)) => items.push(node),
            Some(Open::Map(_, entries, key)) => match key.take() {
                Some((key, at)) => entries.push(Entry { key, at, value: node }),
                None => {
                    let Kind::Scalar { text, .. } = node.kind else {
                        return Err(Problem::new(&node.at, "uma chave", "tem de ser um texto"));
                    };
                    if !is_directive(&text) && entries.iter().any(|entry| entry.key == text) {
                        return Err(Problem::new(
                            &node.at,
                            format!("a chave {text}"),
                            "está escrita duas vezes",
                        ));
                    }
                    *key = Some((text, node.at));
                }
            },
        }
    }
    root.ok_or_else(|| Problem::new(&start, "o arquivo", "está vazio"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_knows_its_line_and_column() {
        let root = parse("trigger: none\nsteps:\n  - script: |\n      a\n      b\n    displayName: 'Dois'\n")
            .expect("read");
        let step = &root.get("steps").and_then(Node::list).expect("steps")[0];
        assert_eq!(step.get("script").and_then(Node::text), Some("a\nb\n"));
        let entries = step.map().expect("a map");
        assert_eq!(
            (entries[1].key.as_str(), entries[1].at.line, entries[1].at.column),
            ("displayName", 6, 5)
        );
        assert!(!step.get("displayName").expect("a name").is_empty());
        assert!(parse("a:\n").expect("read").get("a").expect("a").is_empty());
        assert!(!parse("a: ''\n").expect("read").get("a").expect("a").is_empty());
    }

    #[test]
    fn what_azure_does_not_take_is_said_with_its_line() {
        let wrong = |text: &str| {
            let problem = parse(text).expect_err(text);
            (problem.at.line, format!("{} {}", problem.what, problem.why))
        };
        assert_eq!(wrong("a: 1\na: 2\n"), (2, "a chave a está escrita duas vezes".to_owned()));
        assert_eq!(wrong("a: &x 1\n").0, 1);
        assert_eq!(wrong("a: 1\nb: *x\n").0, 2);
        assert_eq!(wrong("a: 1\n---\nb: 2\n").1, "um segundo documento (---) o arquivo tem um pipeline só");
        assert_eq!(wrong("").1, "o arquivo está vazio");
        assert_eq!(wrong("a:\n  - b\n c: [1\n").1.split(':').next(), Some("o YAML não é válido"));
        assert!(wrong(&"[".repeat(5000)).1.starts_with("o YAML"));
        assert!(wrong(&"- ".repeat(150)).1.starts_with("o YAML"));
        assert_eq!(parse("${{ if a }}:\n  x: 1\n${{ if a }}:\n  y: 1\n").map(|_| ()), Ok(()));
    }
}
