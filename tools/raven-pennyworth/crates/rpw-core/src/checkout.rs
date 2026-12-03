//! A parameter that is a folder with a git checkout (#1216): what it stands at, so a build may run on
//! another machine with the same files, and how that machine gets them.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ravenrs_process::Spec;
use rpw_plugin_api::CiError;
use serde::{Deserialize, Serialize};

const LOOK: Duration = Duration::from_secs(5);
const FETCH: Duration = Duration::from_secs(10 * 60);

/// What a checkout stands at: all another machine needs to have the same files.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkout {
    /// The parameter that holds the folder.
    pub parameter: String,
    /// The folder, on the machine it is on.
    pub folder: String,
    /// Where `folder` is in the repository: empty at its root, else `tools/app/`.
    #[serde(default)]
    pub prefix: String,
    /// The address of the repository.
    pub repo: String,
    /// The branch, when the checkout is on one.
    #[serde(default)]
    pub branch: Option<String>,
    /// The commit.
    pub commit: String,
}

fn git(folder: &Path, args: &[&str], within: Duration) -> Result<Vec<String>, String> {
    let output = Spec::new("git")
        // The folder comes from whoever asked for the build: nothing it configures runs here.
        .args(["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null"])
        .args(["-C".to_owned(), folder.display().to_string()])
        .args(args.iter().map(|arg| (*arg).to_owned()))
        .allow_env("SSH_AUTH_SOCK")
        .env("GIT_TERMINAL_PROMPT", "0")
        .timeout(within)
        .output()
        .map_err(|e| e.to_string())?;
    if output.end.success() {
        Ok(output.stdout)
    } else {
        Err(output.stderr.last().cloned().unwrap_or_else(|| format!("git {} falhou", args[0])))
    }
}

fn first(lines: Vec<String>) -> String {
    lines.into_iter().next().unwrap_or_default().trim().to_owned()
}

/// What the checkout at `folder` stands at, for the parameter `parameter`; else why no other machine
/// can have its files, in words.
pub fn look(parameter: &str, folder: &str) -> Result<Checkout, String> {
    let at = Path::new(folder);
    let commit = first(
        git(at, &["rev-parse", "HEAD"], LOOK).map_err(|_| format!("{folder} não é um checkout do git"))?,
    );
    if !git(at, &["status", "--porcelain"], LOOK)?.is_empty() {
        return Err("a pasta tem mudanças fora de um commit".to_owned());
    }
    let holders = git(at, &["branch", "-r", "--contains", &commit], LOOK)?;
    if holders.iter().all(|line| line.trim().is_empty()) {
        return Err("o commit não foi publicado".to_owned());
    }
    let repo = first(
        git(at, &["remote", "get-url", "origin"], LOOK)
            .map_err(|_| "a pasta não tem o remoto origin".to_owned())?,
    );
    let here = repo.starts_with(['-', '.'])
        || repo.starts_with("file:")
        || repo.is_empty()
        || crate::placement::is_local_path(&repo);
    if here {
        return Err("o remoto origin é uma pasta desta máquina".to_owned());
    }
    let branch = git(at, &["symbolic-ref", "--short", "-q", "HEAD"], LOOK)
        .ok()
        .map(first)
        .filter(|branch| !branch.is_empty());
    let prefix = git(at, &["rev-parse", "--show-prefix"], LOOK).map(first).unwrap_or_default();
    Ok(Checkout { parameter: parameter.to_owned(), folder: folder.to_owned(), prefix, repo, branch, commit })
}

/// Where the folder of `checkout` is, with its files in `root`.
pub fn folder_in(root: &Path, checkout: &Checkout) -> PathBuf {
    match checkout.prefix.trim_end_matches('/') {
        "" => root.to_path_buf(),
        prefix => root.join(prefix),
    }
}

/// Puts the files of `checkout` in `root`, and says where its folder is there. The branches of
/// `origin` come with it, so what compares with `origin/main` works as it does where the folder came
/// from. What the build left and git ignores (`target`) stays, so the next one starts warm.
pub fn fetch(root: &Path, checkout: &Checkout) -> Result<PathBuf, CiError> {
    let said = |e: String| CiError::failed(format!("trazer o commit {}: {e}", checkout.commit));
    std::fs::create_dir_all(root).map_err(|e| said(e.to_string()))?;
    if !root.join(".git").exists() {
        git(root, &["init", "-q"], LOOK).map_err(said)?;
    }
    if git(root, &["remote", "add", "--", "origin", &checkout.repo], LOOK).is_err() {
        git(root, &["remote", "set-url", "--", "origin", &checkout.repo], LOOK).map_err(said)?;
    }
    git(root, &["fetch", "-q", "--no-tags", "--prune", "origin"], FETCH).map_err(said)?;
    let whole = format!("{}^{{commit}}", checkout.commit);
    if git(root, &["cat-file", "-e", &whole], LOOK).is_err() {
        // Its branch is gone from there, and the commit may still be.
        git(root, &["fetch", "-q", "--no-tags", "origin", &checkout.commit], FETCH).map_err(said)?;
    }
    git(root, &["checkout", "-q", "--detach", "--force", &checkout.commit], FETCH).map_err(said)?;
    git(root, &["clean", "-ffdq"], FETCH).map_err(said)?;
    Ok(folder_in(root, checkout))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn run(folder: &Path, args: &[&str]) -> String {
        let args: Vec<&str> =
            ["-c", "user.name=t", "-c", "user.email=t@example.test"].iter().chain(args).copied().collect();
        first(git(folder, &args, LOOK).unwrap())
    }

    /// A repository with one commit, which `origin` is said to have.
    fn repository(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("rpw-checkout-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(folder.join("tools/app")).unwrap();
        std::fs::write(folder.join("tools/app/a.txt"), "um").unwrap();
        std::fs::write(folder.join(".gitignore"), "target\n").unwrap();
        run(&folder, &["init", "-q", "-b", "main"]);
        run(&folder, &["add", "."]);
        run(&folder, &["commit", "-q", "-m", "um"]);
        run(&folder, &["remote", "add", "origin", "https://example.test/app.git"]);
        run(&folder, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        folder
    }

    #[test]
    fn a_published_checkout_says_all_another_machine_needs() {
        let folder = repository("published");
        let inside = folder.join("tools/app");
        let found = look("PASTA", &inside.display().to_string()).unwrap();
        assert_eq!(found.repo, "https://example.test/app.git");
        assert_eq!(found.branch.as_deref(), Some("main"));
        assert_eq!(found.prefix, "tools/app/");
        assert_eq!(found.commit, run(&folder, &["rev-parse", "HEAD"]));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_commit_comes_whole_with_origin_and_what_git_ignores_stays() {
        let from = repository("from");
        let mut checkout = look("PASTA", &from.join("tools/app").display().to_string()).unwrap();
        checkout.repo = from.display().to_string();
        let root = std::env::temp_dir().join(format!("rpw-checkout-to-{}", uuid::Uuid::new_v4()));
        let folder = fetch(&root, &checkout).unwrap();
        assert_eq!(folder, root.join("tools/app"));
        assert_eq!(std::fs::read_to_string(folder.join("a.txt")).unwrap(), "um");
        assert_eq!(run(&root, &["rev-parse", "origin/main"]), checkout.commit);
        std::fs::create_dir_all(root.join("target")).unwrap();
        std::fs::write(root.join("target/quente"), "1").unwrap();
        std::fs::write(root.join("sobra.txt"), "1").unwrap();
        std::fs::write(folder.join("a.txt"), "mudou").unwrap();
        fetch(&root, &checkout).unwrap();
        assert!(root.join("target/quente").exists() && !root.join("sobra.txt").exists());
        assert_eq!(std::fs::read_to_string(folder.join("a.txt")).unwrap(), "um");
        checkout.commit = "0".repeat(40);
        assert!(fetch(&root, &checkout).unwrap_err().to_string().contains("trazer o commit 0000"));
        std::fs::remove_dir_all(from).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_only_this_machine_has_is_said() {
        let folder = repository("unpublished");
        let path = folder.display().to_string();
        std::fs::write(folder.join("b.txt"), "dois").unwrap();
        assert_eq!(look("PASTA", &path).unwrap_err(), "a pasta tem mudanças fora de um commit");
        run(&folder, &["add", "."]);
        run(&folder, &["commit", "-q", "-m", "dois"]);
        assert_eq!(look("PASTA", &path).unwrap_err(), "o commit não foi publicado");
        run(&folder, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        run(&folder, &["remote", "set-url", "origin", "/srv/app.git"]);
        assert_eq!(look("PASTA", &path).unwrap_err(), "o remoto origin é uma pasta desta máquina");
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(look("PASTA", &path).unwrap_err().ends_with("não é um checkout do git"));
    }

    #[test]
    fn another_machine_gets_the_commit_and_keeps_what_git_ignores() {
        let origin = repository("origin");
        let root = std::env::temp_dir().join(format!("rpw-checkout-root-{}", uuid::Uuid::new_v4()));
        let mut checkout = Checkout {
            parameter: "PASTA".to_owned(),
            folder: "/Users/alguem/app/tools/app".to_owned(),
            prefix: "tools/app/".to_owned(),
            repo: origin.display().to_string(),
            branch: Some("main".to_owned()),
            commit: run(&origin, &["rev-parse", "HEAD"]),
        };
        let folder = fetch(&root, &checkout).unwrap();
        assert_eq!(std::fs::read_to_string(folder.join("a.txt")).unwrap(), "um");
        std::fs::create_dir_all(root.join("target")).unwrap();
        std::fs::write(root.join("target/kept"), "").unwrap();
        std::fs::write(folder.join("a.txt"), "sujo").unwrap();
        std::fs::write(folder.join("left"), "").unwrap();
        std::fs::write(origin.join("tools/app/a.txt"), "dois").unwrap();
        run(&origin, &["commit", "-q", "-am", "dois"]);
        checkout.commit = run(&origin, &["rev-parse", "HEAD"]);
        let folder = fetch(&root, &checkout).unwrap();
        assert_eq!(std::fs::read_to_string(folder.join("a.txt")).unwrap(), "dois");
        assert!(root.join("target/kept").exists() && !folder.join("left").exists());
        checkout.commit = "0".repeat(40);
        assert!(fetch(&root, &checkout).unwrap_err().to_string().contains("trazer o commit 000"));
        std::fs::remove_dir_all(origin).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}
