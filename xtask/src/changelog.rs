//! One note of change per pull request (#1151).
//!
//! Every pull request used to add its line at the top of `CHANGELOG.md`, so merging one put all the
//! others in conflict. A change now writes `changelog.d/<issue>.md`, a file of its own, and
//! `cargo xtask changelog` puts the notes into `## [Unreleased]` when a version is closed. The
//! format is in `changelog.d/README.md`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::run::{Check, Done, failure};

/// Where the notes are, from the root.
const FOLDER: &str = "changelog.d";
const CHANGELOG: &str = "CHANGELOG.md";
const UNRELEASED: &str = "## [Unreleased]";

/// The headings of a version, in the order the changelog has them.
const HEADINGS: &[&str] = &["### Breaking", "### Added", "### Changed", "### Fixed"];

/// The part of the changelog a note goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Breaking,
    Added,
    Fixed,
}

impl Section {
    const ALL: [Section; 3] = [Section::Breaking, Section::Added, Section::Fixed];

    fn parse(word: &str) -> Option<Section> {
        match word {
            "breaking" => Some(Section::Breaking),
            "added" => Some(Section::Added),
            "fixed" => Some(Section::Fixed),
            _ => None,
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Section::Breaking => HEADINGS[0],
            Section::Added => HEADINGS[1],
            Section::Fixed => HEADINGS[3],
        }
    }
}

/// A note as its file says it.
#[derive(Debug, PartialEq, Eq)]
struct Note {
    /// The issue, then which note of that issue it is: `1132-2.md` is the second one of #1132.
    order: (u32, u32),
    file: PathBuf,
    section: Section,
    /// The bullets, with no blank line before or after them.
    text: String,
}

/// The issue and the part a note's file name says: `1132.md` is (1132, 1) and `1132-2.md` (1132, 2).
fn order_of(name: &str) -> Option<(u32, u32)> {
    let stem = name.strip_suffix(".md")?;
    let (issue, part) = match stem.split_once('-') {
        Some((issue, part)) => (issue, part.parse().ok()?),
        None => (stem, 1),
    };
    Some((issue.parse().ok()?, part))
}

/// Reads a note, or says what is wrong with it.
fn parse(file: &Path, text: &str) -> Result<Note, String> {
    let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let order = order_of(&name).ok_or_else(|| {
        format!("{FOLDER}/{name}: the name is the issue's number, as 1132.md, or 1132-2.md for a second note")
    })?;
    let mut lines = text.lines();
    let word = lines.next().unwrap_or_default().trim();
    let section = Section::parse(word).ok_or_else(|| {
        format!(
            "{FOLDER}/{name}: the first line is the section, breaking, added or fixed, and it is \"{word}\""
        )
    })?;
    let text = lines.collect::<Vec<_>>().join("\n").trim().to_owned();
    if !text.starts_with("- ") {
        return Err(format!(
            "{FOLDER}/{name}: after the section come the bullets, each one starting with \"- \""
        ));
    }
    Ok(Note { order, file: file.to_owned(), section, text })
}

/// The notes in `changelog.d`, by issue; or everything that is wrong with them.
fn notes(root: &Path) -> Result<Vec<Note>, Vec<String>> {
    let (mut notes, mut problems) = (Vec::new(), Vec::new());
    for entry in fs::read_dir(root.join(FOLDER)).into_iter().flatten().flatten() {
        let file = entry.path();
        if file.extension().is_none_or(|end| end != "md") || entry.file_name() == "README.md" {
            continue;
        }
        let read = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()));
        match read.and_then(|text| parse(&file, &text)) {
            Ok(note) => notes.push(note),
            Err(problem) => problems.push(problem),
        }
    }
    if !problems.is_empty() {
        problems.sort();
        return Err(problems);
    }
    notes.sort_by_key(|note| note.order);
    Ok(notes)
}

/// Where the unreleased version starts and ends in the lines of the changelog: the line after its
/// heading, and the heading of the version before it.
fn unreleased(lines: &[String]) -> Option<(usize, usize)> {
    let start = lines.iter().position(|line| line.trim_end() == UNRELEASED)? + 1;
    let end =
        lines[start..].iter().position(|line| line.starts_with("## ")).map_or(lines.len(), |at| start + at);
    Some((start, end))
}

/// The changelog with the notes at the top of their sections of the unreleased version.
fn assemble(changelog: &str, notes: &[Note]) -> Result<String, String> {
    let mut lines: Vec<String> = changelog.lines().map(str::to_owned).collect();
    for section in Section::ALL {
        let texts: Vec<&str> =
            notes.iter().filter(|note| note.section == section).map(|note| note.text.as_str()).collect();
        if texts.is_empty() {
            continue;
        }
        let (start, end) =
            unreleased(&lines).ok_or_else(|| format!("{CHANGELOG} has no \"{UNRELEASED}\" heading"))?;
        let heading = section.heading();
        let new = texts.iter().flat_map(|text| text.lines()).map(str::to_owned);
        let there = lines[start..end].iter().position(|line| line.trim_end() == heading);
        match there {
            Some(at) => {
                // Over the blank line under the heading, right before the entries already there.
                let mut at = start + at + 1;
                let blank = at < end && lines[at].trim().is_empty();
                if blank {
                    at += 1;
                }
                let first = (!blank).then(String::new);
                let block: Vec<String> = first.into_iter().chain(new).collect();
                lines.splice(at..at, block);
            }
            None => {
                // A section that is not there goes before the first that comes after it.
                let after = HEADINGS
                    .iter()
                    .position(|known| *known == heading)
                    .map_or(&[][..], |at| &HEADINGS[at + 1..]);
                let at = lines[start..end]
                    .iter()
                    .position(|line| after.contains(&line.trim_end()))
                    .map_or(end, |at| start + at);
                let mut block = Vec::new();
                if !lines[at - 1].trim().is_empty() {
                    block.push(String::new());
                }
                block.extend([heading.to_owned(), String::new()]);
                block.extend(new);
                block.push(String::new());
                lines.splice(at..at, block);
            }
        }
    }
    Ok(lines.join("\n") + "\n")
}

/// Moves the notes into the changelog and says how many there were. With `only_show`, the notes as
/// they would go in are printed and nothing is written.
fn collect(root: &Path, only_show: bool) -> Result<usize, Vec<String>> {
    let notes = notes(root)?;
    if notes.is_empty() {
        return Ok(0);
    }
    let path = root.join(CHANGELOG);
    let problem = |problem: String| vec![problem];
    let changelog = fs::read_to_string(&path).map_err(|e| problem(format!("{CHANGELOG}: {e}")))?;
    let assembled = assemble(&changelog, &notes).map_err(problem)?;
    if only_show {
        for section in Section::ALL {
            let mut of_section = notes.iter().filter(|note| note.section == section).peekable();
            if of_section.peek().is_some() {
                println!("{}\n", section.heading());
                of_section.for_each(|note| println!("{}", note.text));
                println!();
            }
        }
        return Ok(notes.len());
    }
    fs::write(&path, assembled).map_err(|e| problem(format!("{CHANGELOG}: {e}")))?;
    for note in &notes {
        fs::remove_file(&note.file).map_err(|e| problem(format!("{}: {e}", note.file.display())))?;
    }
    Ok(notes.len())
}

/// `cargo xtask changelog [--check]`. Returns the process's exit code.
pub fn task(root: &Path, args: &[String]) -> i32 {
    let only_show = match args {
        [] => false,
        [flag] if flag == "--check" => true,
        _ => {
            eprintln!("error: cargo xtask changelog [--check], and got: {}", args.join(" "));
            return 2;
        }
    };
    match collect(root, only_show) {
        Ok(0) => println!("no note in {FOLDER}"),
        Ok(count) if only_show => println!("{count} note(s) would go into {UNRELEASED}; nothing was written"),
        Ok(count) => println!("{count} note(s) are in {UNRELEASED} of {CHANGELOG} now, out of {FOLDER}"),
        Err(problems) => {
            problems.iter().for_each(|problem| eprintln!("error: {problem}"));
            return 1;
        }
    }
    0
}

/// A file of a pull request: how it changed (`A`, `M` or `D`, as git says) and its path.
type Change = (char, String);

/// Whether a change to the file is one the changelog tells: code of the library or of a tool, not
/// documents, tests, or what Cargo and the checks write.
fn tells(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    ["crates/", "camadas/", "tools/"].iter().any(|folder| path.starts_with(folder))
        && !path.split('/').any(|part| part == "tests" || part == "benches")
        && !name.ends_with(".md")
        && !["Cargo.lock", "public-api.txt", "tests.rs"].contains(&name)
}

fn is_note(path: &str) -> bool {
    path.strip_prefix(FOLDER)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|name| order_of(name).is_some())
}

/// The lines of the unreleased version.
fn unreleased_lines(changelog: &str) -> Vec<String> {
    let lines: Vec<String> = changelog.lines().map(str::to_owned).collect();
    unreleased(&lines).map_or_else(Vec::new, |(start, end)| lines[start..end].to_vec())
}

/// What is wrong with how a pull request tells its change, given its files and the changelog before
/// and after it.
fn problems(changes: &[Change], before: &str, after: &str) -> Vec<String> {
    // The pull request of a version takes the notes out and closes the unreleased version.
    if changes.iter().any(|(how, path)| *how == 'D' && is_note(path)) {
        return Vec::new();
    }
    let mut problems = Vec::new();
    let known = unreleased_lines(before);
    if unreleased_lines(after).iter().any(|line| line.starts_with("- ") && !known.contains(line)) {
        problems.push(format!(
            "{CHANGELOG}: a pull request does not write in {UNRELEASED}; move its lines to {FOLDER}/<issue>.md \
             ({FOLDER}/README.md)"
        ));
    }
    let told = changes.iter().any(|(how, path)| *how != 'D' && is_note(path));
    if let Some((_, path)) = changes.iter().find(|(_, path)| tells(path))
        && !told
    {
        problems.push(format!(
            "{path} changed and no note tells it: create {FOLDER}/<issue>.md ({FOLDER}/README.md)"
        ));
    }
    problems
}

fn report(problems: &[String]) -> Done {
    if problems.is_empty() {
        return Ok(());
    }
    problems.iter().for_each(|problem| eprintln!("{problem}"));
    Err(failure(format!("{} problem(s) with the notes of change (#1151)", problems.len())))
}

/// The step of `cargo xtask pr`: the notes can be read, and the pull request against `base` has its own.
pub fn pull_request(check: &Check, base: &str) -> Done {
    let mut found = notes(&check.root).err().unwrap_or_default();
    let fork = check.output("git", &["merge-base", "HEAD", base])?;
    let fork = fork.trim();
    let diff = check.output("git", &["diff", "--name-status", "--no-renames", fork])?;
    let new = check.output("git", &["ls-files", "--others", "--exclude-standard"])?;
    let mut changes: Vec<Change> = diff
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(how, path)| (how.chars().next().unwrap_or('M'), path.to_owned()))
        .collect();
    changes.extend(new.lines().map(|path| ('A', path.to_owned())));
    let before = check.output("git", &["show", &format!("{fork}:{CHANGELOG}")])?;
    let after =
        fs::read_to_string(check.root.join(CHANGELOG)).map_err(|e| failure(format!("{CHANGELOG}: {e}")))?;
    found.extend(problems(&changes, &before, &after));
    report(&found)
}

/// The step of `cargo xtask release`: a version is closed with its notes in the changelog.
pub fn none_left(root: &Path) -> Done {
    match notes(root) {
        Err(problems) => report(&problems),
        Ok(notes) if notes.is_empty() => Ok(()),
        Ok(notes) => report(&[format!(
            "{} note(s) left in {FOLDER}: put them in {CHANGELOG} with `cargo xtask changelog`",
            notes.len()
        )]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANGELOG_TEXT: &str = "# Changelog\n\n## [Unreleased]\n\n### Breaking\n\n- old breaking\n\n### Added\n\n\
                                  - old added\n\n## [27.1.28] - 2026-11-14\n\n### Fixed\n\n- old fixed\n";

    /// A repository of its own under the system's temporary directory, removed when dropped.
    struct Repo(PathBuf);

    impl Repo {
        fn new(name: &str) -> Repo {
            let dir = std::env::temp_dir().join(format!("xtask-changelog-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join(FOLDER)).unwrap();
            fs::write(dir.join(CHANGELOG), CHANGELOG_TEXT).unwrap();
            fs::write(dir.join(FOLDER).join("README.md"), "# Notes\n").unwrap();
            Repo(dir)
        }

        fn note(&self, name: &str, text: &str) {
            fs::write(self.0.join(FOLDER).join(name), text).unwrap();
        }

        fn changelog(&self) -> String {
            fs::read_to_string(self.0.join(CHANGELOG)).unwrap()
        }

        fn files(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(self.0.join(FOLDER))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn changed(files: &[(char, &str)]) -> Vec<Change> {
        files.iter().map(|(how, path)| (*how, (*path).to_owned())).collect()
    }

    #[test]
    fn the_notes_go_to_their_sections_by_issue_and_leave_the_folder() {
        let repo = Repo::new("collect");
        repo.note("1201.md", "added\n\n- second\n");
        repo.note("1200.md", "added\n\n- first\n  goes on\n");
        repo.note("1200-2.md", "breaking\n\n- breaks\n");
        repo.note("1202.md", "fixed\n\n- fixes\n");
        assert_eq!(collect(&repo.0, false), Ok(4));
        assert_eq!(
            repo.changelog(),
            "# Changelog\n\n## [Unreleased]\n\n### Breaking\n\n- breaks\n- old breaking\n\n### Added\n\n- first\n  \
             goes on\n- second\n- old added\n\n### Fixed\n\n- fixes\n\n## [27.1.28] - 2026-11-14\n\n### Fixed\n\n\
             - old fixed\n"
        );
        assert_eq!(repo.files(), ["README.md"]);
    }

    #[test]
    fn a_note_of_no_known_section_stops_it_and_writes_nothing() {
        let repo = Repo::new("section");
        repo.note("1200.md", "added\n\n- first\n");
        repo.note("1201.md", "novo\n\n- second\n");
        let problems = collect(&repo.0, false).unwrap_err();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("1201.md") && problems[0].contains("breaking, added or fixed"));
        assert_eq!(repo.changelog(), CHANGELOG_TEXT);
        assert_eq!(repo.files(), ["1200.md", "1201.md", "README.md"]);
    }

    #[test]
    fn showing_writes_nothing() {
        let repo = Repo::new("show");
        repo.note("1200.md", "added\n\n- first\n");
        assert_eq!(collect(&repo.0, true), Ok(1));
        assert_eq!(repo.changelog(), CHANGELOG_TEXT);
        assert_eq!(repo.files(), ["1200.md", "README.md"]);
        assert!(none_left(&repo.0).is_err(), "a release asks for the notes in the changelog");
    }

    #[test]
    fn a_change_of_code_needs_its_note() {
        let code = ('M', "crates/ravenrs-core/src/civil.rs");
        let found = problems(&changed(&[code]), CHANGELOG_TEXT, CHANGELOG_TEXT);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("changelog.d/<issue>.md"));
        let with_note = changed(&[code, ('A', "changelog.d/1200.md")]);
        assert!(problems(&with_note, CHANGELOG_TEXT, CHANGELOG_TEXT).is_empty());
        // The folder's own README is no note.
        assert_eq!(
            problems(&changed(&[code, ('M', "changelog.d/README.md")]), CHANGELOG_TEXT, CHANGELOG_TEXT).len(),
            1
        );
    }

    #[test]
    fn documents_and_tests_need_no_note() {
        let files = changed(&[
            ('M', "docs/QUALITY.md"),
            ('M', "crates/ravenrs-core/README.md"),
            ('A', "crates/ravenrs-widgets/tests/suite/dock.rs"),
            ('M', "camadas/nucleo/Cargo.lock"),
            ('M', "examples/calculator/src/main.rs"),
        ]);
        assert!(problems(&files, CHANGELOG_TEXT, CHANGELOG_TEXT).is_empty());
    }

    #[test]
    fn a_line_written_in_the_unreleased_version_is_refused() {
        let after = CHANGELOG_TEXT.replace("- old added", "- by hand\n- old added");
        let found = problems(&changed(&[('M', CHANGELOG)]), CHANGELOG_TEXT, &after);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("changelog.d/<issue>.md"));
        // A correction to a version already out is not.
        let older = CHANGELOG_TEXT.replace("- old fixed", "- old fixed, well told");
        assert!(problems(&changed(&[('M', CHANGELOG)]), CHANGELOG_TEXT, &older).is_empty());
    }

    #[test]
    fn the_pull_request_of_a_version_takes_the_notes_out() {
        let after = CHANGELOG_TEXT.replace("- old added", "- first\n- old added");
        let files = changed(&[
            ('M', CHANGELOG),
            ('D', "changelog.d/1200.md"),
            ('M', "crates/ravenrs-perf/Cargo.toml"),
        ]);
        assert!(problems(&files, CHANGELOG_TEXT, &after).is_empty());
    }

    #[test]
    fn the_notes_of_this_repository_can_be_read() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        assert_eq!(notes(&root).err(), None);
    }
}
