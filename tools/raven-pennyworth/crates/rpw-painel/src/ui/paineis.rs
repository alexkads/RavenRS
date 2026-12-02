//! The panels of the pages that are a `DockArea` (#1225; D-02 of the board): the build, the
//! pipeline and the queue. Each page has an arrangement of its own, kept in the panel's
//! [`Storage`] when a person ends a change (a file on the desktop, IndexedDB in a browser) and read
//! back the next time the page opens; "Restaurar painéis" in the palette puts the page's back as it
//! came. A narrow window starts with the side panels hidden at their edges; a phone has no docks.

use std::rc::Rc;

use ravenrs::prelude::*;

use super::S;

/// The pages that lay out their panels in a `DockArea`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arranjo {
    /// The page of a build: the stages on top, the log in the center, the details at the right and
    /// what the build left at the bottom.
    Build,
    /// The editor of a pipeline: the text in the center, the problems at the bottom.
    Pipeline,
    /// Converter Jenkinsfile: the two texts side by side, what was not converted at the bottom.
    Conversor,
    /// The queue: the agents' lanes in the center, what waits at the right, the agents at the bottom.
    Fila,
}

impl Arranjo {
    fn index(self) -> usize {
        self as usize
    }

    /// The name it is kept under.
    fn key(self) -> &'static str {
        match self {
            Arranjo::Build => "paineis-build.txt",
            Arranjo::Pipeline => "paineis-pipeline.txt",
            Arranjo::Conversor => "paineis-conversor.txt",
            Arranjo::Fila => "paineis-fila.txt",
        }
    }

    /// The panels it has, every one that may show.
    pub(crate) fn panels(self) -> &'static [&'static str] {
        match self {
            Arranjo::Build => {
                &["estagios", "log", "detalhes", "explicar", "testes", "artefatos", "parametros", "plugins"]
            }
            Arranjo::Pipeline => &["editor", "problemas"],
            Arranjo::Conversor => &["jenkinsfile", "gerado", "pendencias"],
            Arranjo::Fila => &["agenda", "esperando", "agentes"],
        }
    }

    /// How it comes, as D-02 draws it; in a narrow window the side panels wait at their edges.
    pub(crate) fn padrao(self, narrow: bool) -> DockLayout {
        let mut layout = match self {
            Arranjo::Build => DockLayout::new()
                .top(DockNode::tabs(["estagios"]), 210.0)
                .center(DockNode::tabs(["log"]))
                .right(DockNode::tabs(["detalhes", "explicar"]), 320.0)
                .bottom(DockNode::tabs(["testes", "artefatos", "parametros", "plugins"]), 240.0),
            Arranjo::Pipeline => DockLayout::new()
                .center(DockNode::tabs(["editor"]))
                .bottom(DockNode::tabs(["problemas"]), 170.0),
            Arranjo::Conversor => DockLayout::new()
                .center(DockNode::horizontal([DockNode::tabs(["jenkinsfile"]), DockNode::tabs(["gerado"])]))
                .bottom(DockNode::tabs(["pendencias"]), 170.0),
            Arranjo::Fila => DockLayout::new()
                .center(DockNode::tabs(["agenda"]))
                .right(DockNode::tabs(["esperando"]), 360.0)
                .bottom(DockNode::tabs(["agentes"]), 230.0),
        };
        if narrow {
            let hide: &[&str] = match self {
                Arranjo::Build => &["detalhes", "explicar"],
                Arranjo::Fila => &["esperando"],
                Arranjo::Pipeline | Arranjo::Conversor => &[],
            };
            for id in hide {
                layout.auto_hide(id);
            }
        }
        layout.reconcile(self.panels());
        layout
    }
}

impl S {
    /// The arrangement of `which`: the one kept, else how it comes. Read once, then shared.
    pub(crate) fn arranjo(&self, which: Arranjo) -> State<DockLayout> {
        if let Some(kept) = &self.docks.borrow()[which.index()] {
            return kept.clone();
        }
        let saved = self
            .storage
            .borrow()
            .read(which.key())
            .ok()
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| DockLayout::parse(&text).ok())
            .map(|mut layout| {
                // A panel that came in a newer version shows; one that left is gone.
                layout.reconcile(which.panels());
                layout
            });
        let state = State::new(saved.unwrap_or_else(|| which.padrao(self.narrow())));
        self.docks.borrow_mut()[which.index()] = Some(state.clone());
        state
    }

    /// Keeps `layout` as the arrangement of `which`, for the next time.
    pub(crate) fn guardar(&self, which: Arranjo, layout: &DockLayout) {
        if let Err(e) = self.storage.borrow().write(which.key(), layout.to_text().as_bytes()) {
            self.message.set(format!("Não guardou o arranjo dos painéis: {e}"));
        }
    }

    /// Puts the panels of `which` back as they came, and forgets the kept arrangement.
    pub(crate) fn restaurar(&self, which: Arranjo) {
        let _ = self.storage.borrow().remove(which.key());
        self.arranjo(which).set(which.padrao(self.narrow()));
        self.message.set("Painéis restaurados.".to_owned());
    }

    /// The arrangement of the page shown, when it is one of the docked pages.
    pub(crate) fn arranjo_da_pagina(&self) -> Option<Arranjo> {
        match self.page.get() {
            super::Pagina::Build(..) => Some(Arranjo::Build),
            super::Pagina::Configuracao if self.converting() => Some(Arranjo::Conversor),
            super::Pagina::Configuracao => Some(Arranjo::Pipeline),
            super::Pagina::Fila => Some(Arranjo::Fila),
            _ => None,
        }
    }

    /// A `DockArea` of `which` over these panels, keeping what a person ends.
    pub(crate) fn doca(
        self: &Rc<Self>,
        which: Arranjo,
        panels: Vec<DockPanel>,
        content: impl Fn(&str) -> AnyView + 'static,
        label: &str,
    ) -> DockArea {
        let s = self.clone();
        DockArea::new(self.arranjo(which).binding(), panels, content)
            .on_end(move |now| s.guardar(which, now))
            .label(label)
    }
}
