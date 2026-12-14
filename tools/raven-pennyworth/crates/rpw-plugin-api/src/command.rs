//! The commands a script writes in its output: `##vso[…]`.
//!
//! A script has only its output to talk to the one that runs it. Azure Pipelines reads lines
//! written as `##vso[area.action name=value;other=value]message`, and Raven Pennyworth reads the
//! same ones, so a script moves from one to the other unchanged (#1250). What is done with each is
//! in [`BuildScope::program_line`](crate::BuildScope::program_line).

use std::collections::BTreeMap;

/// A command read in a line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogCommand {
    /// What it asks for, in small letters: `task.setvariable`.
    pub name: String,
    /// What it says of it, by name in small letters.
    pub properties: BTreeMap<String, String>,
    /// What comes after the brackets.
    pub message: String,
}

impl LogCommand {
    /// The command in `line`, wherever it starts; `None` when the line has none.
    pub fn parse(line: &str) -> Option<Self> {
        const OPEN: &str = "##vso[";
        let inner = &line[line.find(OPEN)? + OPEN.len()..];
        let (head, message) = inner.split_once(']')?;
        let (name, given) = head.trim().split_once(char::is_whitespace).unwrap_or((head.trim(), ""));
        if !name.contains('.') {
            return None;
        }
        let properties = given
            .split(';')
            .filter_map(|part| part.split_once('='))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), unescape(value.trim())))
            .collect();
        Some(Self { name: name.to_ascii_lowercase(), properties, message: unescape(message) })
    }

    /// The property `name`, in small letters.
    pub fn property(&self, name: &str) -> Option<&str> {
        self.properties.get(name).map(String::as_str)
    }

    /// Whether the property `name` says `true`.
    pub fn is(&self, name: &str) -> bool {
        self.property(name).is_some_and(|value| value.eq_ignore_ascii_case("true"))
    }
}

/// What a command cannot write as it is (`;`, `]`, the end of a line, `%`) comes escaped.
fn unescape(text: &str) -> String {
    text.replace("%3B", ";")
        .replace("%5D", "]")
        .replace("%0D", "\r")
        .replace("%0A", "\n")
        .replace("%AZP25", "%")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_has_its_name_what_it_says_and_the_message() {
        let command = LogCommand::parse("##vso[task.setvariable variable=chave;isSecret=true]a%3Bb=c")
            .expect("a command");
        assert_eq!(command.name, "task.setvariable");
        assert_eq!(command.property("variable"), Some("chave"));
        assert!(command.is("issecret") && !command.is("isoutput"));
        assert_eq!(command.message, "a;b=c");
        let issue = LogCommand::parse("  ##vso[task.logissue type=warning]cuidado").expect("a command");
        assert_eq!((issue.property("type"), issue.message.as_str()), (Some("warning"), "cuidado"));
        assert_eq!(LogCommand::parse("##vso[build.updatebuildnumber]7").expect("no properties").message, "7");
    }

    #[test]
    fn a_line_that_is_no_command_is_none() {
        for line in
            ["", "texto", "##vso[sem fim", "##vso[]x", "## vso[task.setvariable variable=x]1", "[a.b c=d]"]
        {
            assert_eq!(LogCommand::parse(line), None, "{line}");
        }
    }
}
