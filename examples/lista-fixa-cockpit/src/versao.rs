//! O app instalado: o instalador padrão dos apps do RavenRS (`install.cmd`, de
//! `crates/ravenrs-app-update/install.cmd.in`) põe o cockpit em `/Applications/Lista Fixa Cockpit.app`,
//! que o mod lista-fixa abre com `open -a "Lista Fixa Cockpit" --args --sessao <id>` (#1185).

use ravenrs_app_update::InstalledApp;

/// O Lista Fixa Cockpit, instalado compilando o branch principal.
pub static APP: InstalledApp = InstalledApp {
    name: "Lista Fixa Cockpit",
    package: "lista-fixa-cockpit",
    home_dir: ".lista-fixa-cockpit",
    bundle_id: "dev.ravenrs.lista-fixa-cockpit",
    icons: "examples/lista-fixa-cockpit/assets",
    mac_category: "public.app-category.developer-tools",
    linux_categories: "Development;",
    source: "https://github.com/alexkads/RavenRS/archive/refs/heads/master.tar.gz",
    env_prefix: "LC",
    installed_env: "LISTA_FIXA_COCKPIT_INSTALLED",
    news_urls: &[
        "https://raw.githubusercontent.com/alexkads/RavenRS/master/examples/lista-fixa-cockpit/novidades.json",
    ],
    history_urls: &[
        "https://raw.githubusercontent.com/alexkads/RavenRS/master/examples/lista-fixa-cockpit/historico-de-novidades.json",
    ],
    installer_url: "https://raw.githubusercontent.com/alexkads/RavenRS/master/examples/lista-fixa-cockpit/install.cmd",
    issues_url: "https://github.com/alexkads/RavenRS/issues",
    version: env!("CARGO_PKG_VERSION"),
    // O instalador a define quando compila.
    installed: option_env!("LISTA_FIXA_COCKPIT_INSTALLED").is_some(),
    history: include_str!("../historico-de-novidades.json"),
};

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::APP;

    #[test]
    fn the_three_release_files_agree() {
        ravenrs_app_update::assert_release_files_agree(Path::new(env!("CARGO_MANIFEST_DIR")));
    }

    #[test]
    fn the_installer_is_the_one_the_template_makes() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("install.cmd");
        ravenrs_app_update::assert_installer_is_current(&APP, &file);
    }
}
