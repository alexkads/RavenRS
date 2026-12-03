#!/usr/bin/env bash
# Builds the whole site into a folder: the home page, the Astro guides, the WebAssembly demos, the playground, the
# component pages and the API docs. The links use RAVENRS_SITE_URL, by default
# the address on GitHub Pages, which serves the site under /RavenRS/.
#
#   scripts/build-site.sh <folder>
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
export RAVENRS_SITE_URL="${RAVENRS_SITE_URL:-https://alexkads.github.io/RavenRS}"
site="${1:?usage: scripts/build-site.sh <folder>}"
mkdir -p "$site"
site="$(cd "$site" && pwd)"

# Metadata-only deployments can reuse a previously published build of this exact release.
if [ -n "${RAVENRS_SITE_ASSETS_FROM:-}" ]; then
    assets="$(cd "$RAVENRS_SITE_ASSETS_FROM" && pwd)"
    case "$site/" in "$assets/"*) echo "output must be outside the reused build" >&2; exit 1;; esac
    version=$(python3 -c 'import pathlib,re; print(re.search(r"\[workspace.package\][\s\S]*?version = \"([^\"]+)\"",pathlib.Path("Cargo.toml").read_text())[1])')
    if ! rg -Fq "$version" "$assets/api/ravenrs/index.html"; then
        echo "the reused API does not match workspace version $version" >&2; exit 1
    fi
    for wasm in pkg/site_home_bg.wasm demo/pkg/component_gallery_bg.wasm; do
        test -f "$assets/$wasm" || { echo "missing published asset: $wasm" >&2; exit 1; }
    done
    rsync -a --exclude=.git "$assets/" "$site/"
    RAVENRS_API_DOCS_DIR="$site/api" ./scripts/check-component-list.py
else
    cargo xtask web hello-world
    cargo xtask web quick-app
    cargo xtask web quick-plan
    cargo xtask web raven-feature-center
    cargo xtask web component-gallery
    cargo xtask web raven-report-designer
    cargo xtask web site-home
    # Each layer of the library is its own workspace (camadas.toml); one target folder gathers their docs.
    for layer in camadas/*/; do
        features=()
        if [ "$layer" = camadas/widgets/ ]; then features=(--features ravenrs-widgets/code); fi
        cargo doc --no-deps --workspace --quiet --manifest-path "${layer}Cargo.toml" ${features[@]+"${features[@]}"}
    done
    ./scripts/check-component-list.py
fi
# Astro + Starlight builds the guides under docs/, their search and the llms.txt files.
npm ci --prefix site --ignore-scripts --no-audit --no-fund
node scripts/build-docs.mjs "$site"
node scripts/test-starlight.mjs "$site"

mkdir -p "$site/demo" "$site/playground" "$site/quick" "$site/hello" "$site/designer" "$site/assets" "$site/components"
# The home page is a RavenRS app: its page and its WebAssembly go at the root.
if [ -z "${RAVENRS_SITE_ASSETS_FROM:-}" ]; then cp -R examples/site-home/web/. "$site/"; fi
cp -R site/public/components/. "$site/components/"
./scripts/gen-component-pages.py "$site/components"
if [ -z "${RAVENRS_SITE_ASSETS_FROM:-}" ]; then cp -R examples/component-gallery/web/. "$site/demo/"; fi
# The playground of every example: its own page over the gallery's build, which `demo/` holds.
cp -R site/public/playground/. "$site/playground/"
if [ -z "${RAVENRS_SITE_ASSETS_FROM:-}" ]; then cp -R examples/hello-world/web/. "$site/hello/"; fi
if [ -z "${RAVENRS_SITE_ASSETS_FROM:-}" ]; then cp -R examples/quick-app/web/. "$site/quick/"; fi
if [ -z "${RAVENRS_SITE_ASSETS_FROM:-}" ]; then cp -R tools/raven-report-designer/web/. "$site/designer/"; fi
# What the installed app reads to learn of a new version, when raw.githubusercontent.com does not answer.
mkdir -p "$site/family-finance"
cp examples/family-finance/novidades.json examples/family-finance/historico-de-novidades.json "$site/family-finance/"
cp -R site/public/assets/. "$site/assets/"
mkdir -p "$site/api"
if [ -z "${RAVENRS_SITE_ASSETS_FROM:-}" ]; then
    cp -R "$CARGO_TARGET_DIR/doc/." "$site/api/"
fi
node scripts/build-seo.mjs "$site"
node scripts/check-site-seo.mjs "$site"
