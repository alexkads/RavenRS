Closes #

**What this changes and why**

**How it was tested**

- [ ] `cargo xtask pr` passes, with the total time and the three slowest steps it printed, and whether the build directory started empty (`cargo xtask release` before a release; it needs `cargo install cargo-nextest --locked`)
- [ ] New or changed components have behavior tests and a page in tools/raven-feature-center with every feature (`scripts/feature-center-coverage.py`, skill ravenrs-feature-center)
- [ ] A new app composes the library's components only, is in `camadas.toml`, keeps secrets in the OS keychain and brings its end-to-end scenarios; paste what `raven-test-studio --run-all --no-cache` answered (CONTRIBUTING, "Adding an app")
- [ ] Code or data not written for this pull request is named here with its license, and nothing was taken out of proprietary software (CONTRIBUTING, "Licensing")
- [ ] The change is told in `changelog.d/<issue>.md` (`changelog.d/README.md`), not in CHANGELOG.md; README / docs/PARITY.md updated where relevant

**Limitations: what is not done or was not tested**

<!-- Say plainly what still needs work or could not be checked here (another system, a real service, a manual step). -->
