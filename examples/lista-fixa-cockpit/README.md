# lista-fixa · cockpit

The F1 cockpit of a Claude Code session, drawn on the GPU by RavenRS. The [lista-fixa](https://github.com/alexkads/claude-lista-fixa) mod writes a snapshot of the session to `~/.claude/lista-fixa/cockpit/<session>.json` whenever it changes; this app watches that folder, shows the most recent live session, and wakes the UI only when the file changes.

```bash
cargo run --release --manifest-path examples/lista-fixa-cockpit/Cargo.toml
```

`--demo` shows a sample session; `--demo --layout N` (1 to 8) opens it in one layout.

## Layouts

Picked in the bar on top or with the keys 1 to 8; the choice is kept in `~/.claude/lista-fixa/cockpit-layout`.

1. **Cockpit**: lap, shift lights for the context, a circuit generated from the task list (one sector per task; long or risky tasks become chicanes), sector times, telemetry and the pit radio.
2. **Linha do tempo**, 3. **Foco no agora** (`Chart` `RadialBar`), 4. **Compacto**, 5. **Tempo** (`Timeline`), 6. **Painel de bordo** (`Stat`), 7. **Checklist**, 8. **Zen**.

## RavenRS only

Everything uses RavenRS components and theme tokens. What RavenRS does not have yet lives in `src/provisorio.rs` and `src/pista.rs`, each marked with the issue that replaces it: #1114 LedBar, #1115 ParticleField, #1120 TrackMap. Workarounds are marked too: #1117 Timeline, #1118 RadialBar, #1119 SegmentedControl, #1121–#1125.
