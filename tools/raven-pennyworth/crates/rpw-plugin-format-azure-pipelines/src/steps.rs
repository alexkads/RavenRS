//! The steps of the plugin: what Azure Pipelines does by itself in an agent, and a command has no
//! way to say the same in every system.
//!
//! - `azure-preparar` makes the folders the variables of Azure point at;
//! - `azure-guardar` keeps a file or a folder as an artifact of the build;
//! - `azure-buscar` brings an artifact another stage kept;
//! - `azure-publicaria` says what would be published, and publishes nothing.
//!
//! An artifact is a folder in `.azure/guardados`, which the build keeps at the end, so it passes
//! from one stage to the next as it does in Azure.

use std::path::{Path, PathBuf};

use ravenrs_flows::{Catalog, NodeContext, NodeError, NodeKind, NodeSpec, Ports};
use rpw_plugin_api::BuildScope;
use serde_json::Value;

use crate::variables::AZURE;

/// The folder of the artifacts, from the one of the build.
pub const ARTIFACTS: &str = ".azure/guardados";

/// The step that makes the folders.
pub const PREPARE: &str = "format-azure-pipelines/azure-preparar";
/// The step that keeps an artifact.
pub const KEEP: &str = "format-azure-pipelines/azure-guardar";
/// The step that brings an artifact.
pub const BRING: &str = "format-azure-pipelines/azure-buscar";
/// The step that says what would be published.
pub const WOULD_PUBLISH: &str = "format-azure-pipelines/azure-publicaria";

/// The kind a pipeline names as `uses`: what comes after the name of the plugin.
fn spec(uses: &str) -> NodeSpec {
    NodeSpec::new(uses.split_once('/').map_or(uses, |(_, kind)| kind), 1)
}

/// Adds the steps to `catalog`.
pub fn add(catalog: &mut Catalog) {
    catalog.add(Prepare);
    catalog.add(Keep);
    catalog.add(Bring);
    catalog.add(WouldPublish);
}

fn failed(what: &str, path: &Path, why: &std::io::Error) -> NodeError {
    NodeError::new(format!("{what} {}: {why}", path.display()))
}

/// The folders of Azure, in the one of the build.
#[derive(Clone, Copy, Debug)]
struct Prepare;

impl NodeKind for Prepare {
    fn spec(&self) -> NodeSpec {
        spec(PREPARE).title("Pastas do Azure").input("main").output("main")
    }

    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        let build = BuildScope::of(cx)?;
        let workspace = &build.context().workspace;
        for folder in ["a", "b", "tmp", "TestResults", "guardados"] {
            let folder = workspace.join(AZURE).join(folder);
            std::fs::create_dir_all(&folder).map_err(|why| failed("não criei", &folder, &why))?;
        }
        // Not a file of the repository: `git status` of a script must not see the folder.
        let info = workspace.join(".git").join("info");
        if workspace.join(".git").is_dir() {
            let exclude = info.join("exclude");
            let held = std::fs::read_to_string(&exclude).unwrap_or_default();
            let line = format!("/{AZURE}/");
            if !held.lines().any(|known| known == line) {
                let separator = if held.is_empty() || held.ends_with('\n') { "" } else { "\n" };
                std::fs::create_dir_all(&info)
                    .and_then(|()| std::fs::write(&exclude, format!("{held}{separator}{line}\n")))
                    .map_err(|why| failed("não escrevi em", &exclude, &why))?;
            }
        }
        build.log(&cx.node().id, &format!("as pastas do Azure ficam em {AZURE}, na pasta do build"));
        Ok(BuildScope::pass_on(cx))
    }
}

/// What Azure does not take in the name of an artifact.
pub const NOT_IN_A_NAME: [char; 9] = ['/', '\\', '"', ':', '<', '>', '|', '*', '?'];

/// The name of an artifact, as Azure takes it.
fn artifact(name: &str) -> Result<&str, NodeError> {
    if matches!(name, "" | "." | "..") || name.contains(NOT_IN_A_NAME) {
        Err(NodeError::new(format!("{name:?} não serve de nome de artefato")))
    } else {
        Ok(name)
    }
}

/// `path` with no link and no `..` in it.
fn real(path: &Path) -> Result<PathBuf, NodeError> {
    path.canonicalize().map_err(|why| failed("não achei", path, &why))
}

/// What was copied.
#[derive(Default)]
struct Copied {
    files: usize,
    bytes: u64,
}

impl Copied {
    /// Copies the file or the folder `from` as `to`, without entering the folders in `skip`. A link
    /// to a folder is left out, or a link to a folder above would never end.
    fn copy(&mut self, from: &Path, to: &Path, skip: &[PathBuf]) -> Result<(), NodeError> {
        if from.is_file() {
            if let Some(folder) = to.parent() {
                std::fs::create_dir_all(folder).map_err(|why| failed("não criei", folder, &why))?;
            }
            self.bytes += std::fs::copy(from, to).map_err(|why| failed("não copiei", from, &why))?;
            self.files += 1;
            return Ok(());
        }
        let entries = std::fs::read_dir(from).map_err(|why| failed("não li", from, &why))?;
        for entry in entries {
            let entry = entry.map_err(|why| failed("não li", from, &why))?;
            let path = entry.path();
            let is_link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            if skip.contains(&path) || (is_link && !path.is_file()) {
                continue;
            }
            self.copy(&path, &to.join(entry.file_name()), skip)?;
        }
        Ok(())
    }

    fn say(&self) -> String {
        let files = if self.files == 1 { "1 arquivo".to_owned() } else { format!("{} arquivos", self.files) };
        format!("{files}, {} bytes", self.bytes)
    }
}

/// A parameter of the step of `cx`, with the variables filled.
fn parameter(cx: &NodeContext<'_>, build: &BuildScope, name: &str) -> Option<String> {
    let text = cx.parameter(name).and_then(Value::as_str)?;
    Some(build.step(cx, &[]).fill(text)).filter(|text| !text.is_empty())
}

fn needed(cx: &NodeContext<'_>, build: &BuildScope, name: &str) -> Result<String, NodeError> {
    parameter(cx, build, name)
        .ok_or_else(|| NodeError::new(format!("o passo {} precisa de {name}", cx.node().kind)))
}

/// Keeps `de` (a file or a folder) as the artifact `nome`.
#[derive(Clone, Copy, Debug)]
struct Keep;

impl NodeKind for Keep {
    fn spec(&self) -> NodeSpec {
        spec(KEEP).title("Guardar artefato").input("main").output("main").requires("de").requires("nome")
    }

    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        let build = BuildScope::of(cx)?;
        let workspace = &build.context().workspace;
        let name = needed(cx, &build, "nome")?;
        let artifact = artifact(&name)?;
        let asked = needed(cx, &build, "de")?;
        let from = workspace.join(&asked);
        if !from.exists() {
            return Err(NodeError::new(format!("não há {asked} para guardar como {artifact}")));
        }
        let artifacts = workspace.join(ARTIFACTS);
        std::fs::create_dir_all(&artifacts).map_err(|why| failed("não criei", &artifacts, &why))?;
        let artifacts = real(&artifacts)?;
        // The name is the one asked, and not the one of what a link points at.
        let (named, from) = (from.file_name().map(ToOwned::to_owned), real(&from)?);
        if from.starts_with(&artifacts) {
            return Err(NodeError::new(format!("{asked} já está entre os artefatos guardados")));
        }
        let to = artifacts.join(artifact);
        let mut copied = Copied::default();
        match named.filter(|_| from.is_file()) {
            Some(file) => copied.copy(&from, &to.join(file), &[])?,
            None => {
                let git = workspace.join(".git").canonicalize().ok();
                let skip: Vec<PathBuf> = std::iter::once(artifacts).chain(git).collect();
                copied.copy(&from, &to, &skip)?;
            }
        }
        if copied.files == 0 {
            build.log(
                &cx.node().id,
                &format!("aviso: {asked} está vazia, e o artefato {artifact} ficou sem arquivos"),
            );
        } else {
            build.log(&cx.node().id, &format!("artefato {artifact}: {}", copied.say()));
        }
        Ok(BuildScope::pass_on(cx))
    }
}

/// Brings the artifact `nome` into the folder `para`; without `nome`, each one in a folder with its
/// name.
#[derive(Clone, Copy, Debug)]
struct Bring;

impl NodeKind for Bring {
    fn spec(&self) -> NodeSpec {
        spec(BRING).title("Buscar artefato").input("main").output("main").requires("para")
    }

    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        let build = BuildScope::of(cx)?;
        let workspace = &build.context().workspace;
        let artifacts = workspace.join(ARTIFACTS);
        let asked = needed(cx, &build, "para")?;
        let to = workspace.join(&asked);
        std::fs::create_dir_all(&to).map_err(|why| failed("não criei", &to, &why))?;
        let to = real(&to)?;
        if artifacts.is_dir() && to.starts_with(real(&artifacts)?) {
            return Err(NodeError::new(format!(
                "{asked} fica entre os artefatos guardados: busque em outra pasta"
            )));
        }
        let mut copied = Copied::default();
        let from = match parameter(cx, &build, "nome") {
            Some(name) => {
                let from = artifacts.join(artifact(&name)?);
                if !from.is_dir() {
                    return Err(NodeError::new(format!(
                        "nenhum estágio deste build guardou o artefato {name}"
                    )));
                }
                from
            }
            None => artifacts.clone(),
        };
        if from.is_dir() {
            copied.copy(&from, &to, &[])?;
        }
        build.log(&cx.node().id, &format!("em {asked}: {}", copied.say()));
        Ok(BuildScope::pass_on(cx))
    }
}

/// Says that `o_que` would be published.
#[derive(Clone, Copy, Debug)]
struct WouldPublish;

impl NodeKind for WouldPublish {
    fn spec(&self) -> NodeSpec {
        spec(WOULD_PUBLISH).title("Publicaria").input("main").output("main").requires("o_que")
    }

    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        let build = BuildScope::of(cx)?;
        let what = needed(cx, &build, "o_que")?;
        build.log(&cx.node().id, &format!("pulado por ser publicação: {what}"));
        build.log(
            &cx.node().id,
            "é uma simulação; para publicar de verdade, um administrador liga azure.publicar nos ajustes do job",
        );
        Ok(BuildScope::pass_on(cx))
    }
}
