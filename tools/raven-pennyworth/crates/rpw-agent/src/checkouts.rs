//! The folders a build brings when it runs away from the machine that has them (#1216).
//!
//! A parameter of type `checkout` is a folder of the machine that asked for the build. Sent here,
//! the build finds the same commit in a folder of this agent, kept from one build to the next so
//! what git ignores (`target`) stays warm: `<folder>/checkouts/<job>/<parameter>`, and a second one
//! at the same time gets `<parameter>-2`. A note beside it says which build has it: one that goes on
//! here after the agent fell finds the folder as its steps left it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rpw_plugin_api::CiError;
use rpw_core::agents::Task;
use rpw_core::checkout::{self, Checkout};
use serde_json::Value;

/// How long a folder no build uses is kept.
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The folders of checkouts the builds of this agent have now.
#[derive(Debug, Default)]
pub struct Checkouts(Mutex<HashSet<PathBuf>>);

/// One folder a build has here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brought {
    root: PathBuf,
    run: String,
    checkout: Checkout,
}

fn note(root: &Path) -> PathBuf {
    let mut name = root.as_os_str().to_owned();
    name.push(".run");
    PathBuf::from(name)
}

fn whole(name: &str) -> String {
    name.replace(['/', '\\'], "~")
}

impl Checkouts {
    fn lock(&self) -> MutexGuard<'_, HashSet<PathBuf>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn pick(&self, of: &Path, parameter: &str, run: &str) -> PathBuf {
        let mut using = self.lock();
        let folders = (1..).map(|n| match n {
            1 => of.join(whole(parameter)),
            n => of.join(format!("{}-{n}", whole(parameter))),
        });
        let mut free = None;
        for folder in folders {
            let there = folder.exists();
            if !using.contains(&folder) {
                // Its own, from before the agent fell, whatever its number.
                if there && std::fs::read_to_string(note(&folder)).is_ok_and(|had| had == run) {
                    free = Some(folder);
                    break;
                }
                free = free.or_else(|| Some(folder.clone()));
            } else if !there {
                continue;
            }
            if !there {
                break;
            }
        }
        let folder = free.unwrap_or_else(|| of.join(run));
        using.insert(folder.clone());
        folder
    }

    /// Gives the build `task` a folder here for each checkout that comes with it, and points its
    /// parameters there. Nothing is fetched yet: [`Brought::fetch`].
    pub fn place(&self, dir: &Path, task: &mut Task) -> Vec<Brought> {
        let run = task.lease.id.clone();
        let of = dir.join("checkouts").join(whole(&task.order.job));
        let mut brought = Vec::new();
        for checkout in task.order.went.checkouts.clone() {
            let root = self.pick(&of, &checkout.parameter, &run);
            let here = Value::from(checkout::folder_in(&root, &checkout).display().to_string());
            for item in &mut task.lease.input {
                // The flow reads the parameters from the item it starts with.
                if let Some(value) =
                    item.json.get_mut("params").and_then(|params| params.get_mut(&checkout.parameter))
                {
                    *value = here.clone();
                }
            }
            task.order.parameters.insert(checkout.parameter.clone(), here);
            brought.push(Brought { root, run: run.clone(), checkout });
        }
        brought
    }

    /// The build ended: its folders are free for the next.
    pub fn give(&self, brought: &[Brought]) {
        let mut using = self.lock();
        for one in brought {
            using.remove(&one.root);
        }
    }

    /// Removes the folders no build used for a week.
    pub fn sweep(&self, dir: &Path) {
        self.sweep_older(dir, KEPT);
    }

    fn sweep_older(&self, dir: &Path, kept: Duration) {
        let jobs = std::fs::read_dir(dir.join("checkouts")).into_iter().flatten().flatten();
        for note in jobs.flat_map(|job| std::fs::read_dir(job.path()).into_iter().flatten().flatten()) {
            let path = note.path();
            if path.extension().is_none_or(|e| e != "run") {
                continue;
            }
            let old = note
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|at| at.elapsed().is_ok_and(|quiet| quiet >= kept));
            let root = path.with_extension("");
            // Held while it goes, so no build is given a folder half removed.
            if old && self.lock().insert(root.clone()) {
                let _ = std::fs::remove_dir_all(&root);
                let _ = std::fs::remove_file(&path);
                self.lock().remove(&root);
            }
        }
    }
}

impl Brought {
    /// Whether the folder is as a life before of this same build left it.
    fn is_back(&self) -> bool {
        std::fs::read_to_string(note(&self.root)).is_ok_and(|had| had == self.run)
    }

    /// Brings the commit, unless the build goes on from where it was: what its steps left in the
    /// folder stays then. What it did, in words.
    pub fn fetch(&self) -> Result<String, CiError> {
        let Checkout { parameter, commit, repo, .. } = &self.checkout;
        let commit = commit.get(..10).unwrap_or(commit);
        if self.is_back() {
            return Ok(format!("{parameter}: o commit {commit} já estava aqui, como o build o deixou"));
        }
        // Gone until the commit is whole: a fetch cut in the middle is done again.
        let _ = std::fs::remove_file(note(&self.root));
        let folder = checkout::fetch(&self.root, &self.checkout)?;
        std::fs::write(note(&self.root), &self.run)
            .map_err(|e| CiError::failed(format!("{}: {e}", note(&self.root).display())))?;
        Ok(format!("{parameter}: o commit {commit} de {repo}, em {}", folder.display()))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("rpw-checkouts-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn kept(checkouts: &Checkouts, of: &Path, run: &str) -> PathBuf {
        let root = checkouts.pick(of, "PASTA", run);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(note(&root), run).unwrap();
        root
    }

    #[test]
    fn two_builds_at_once_have_two_folders_and_the_next_finds_the_first_warm() {
        let dir = folder("two");
        let checkouts = Checkouts::default();
        let one = kept(&checkouts, &dir, "a");
        let two = kept(&checkouts, &dir, "b");
        assert_eq!((one.clone(), two.clone()), (dir.join("PASTA"), dir.join("PASTA-2")));
        checkouts.lock().clear();
        assert_eq!(checkouts.pick(&dir, "PASTA", "c"), one);
        assert_eq!(checkouts.pick(&dir, "PASTA", "d"), two);
        assert_eq!(checkouts.pick(&dir, "PASTA", "e"), dir.join("PASTA-3"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_build_that_goes_on_finds_its_own_folder() {
        let dir = folder("back");
        let checkouts = Checkouts::default();
        kept(&checkouts, &dir, "a");
        let two = kept(&checkouts, &dir, "b");
        // The agent fell: none is in use, and the second build comes back first.
        let checkouts = Checkouts::default();
        assert_eq!(checkouts.pick(&dir, "PASTA", "b"), two);
        let back = Brought { root: two, run: "b".to_owned(), checkout: Checkout::default() };
        assert!(back.is_back());
        assert!(back.fetch().unwrap().contains("já estava aqui"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_no_build_used_goes_and_one_in_use_stays() {
        let dir = folder("sweep");
        let checkouts = Checkouts::default();
        let of = dir.join("checkouts").join("ravenrs~pr");
        let (one, two) = (kept(&checkouts, &of, "a"), kept(&checkouts, &of, "b"));
        checkouts.lock().remove(&one);
        checkouts.sweep(&dir);
        assert!(one.exists());
        checkouts.sweep_older(&dir, Duration::ZERO);
        assert!(!one.exists() && !note(&one).exists());
        assert!(two.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
