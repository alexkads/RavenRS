# lista-fixa · cockpit

The F1 cockpit of a Claude Code session, drawn on the GPU by RavenRS. The [lista-fixa](https://github.com/alexkads/claude-lista-fixa) mod writes a snapshot of the session to `~/.claude/lista-fixa/cockpit/<session>.json` whenever it changes; this app watches that folder, shows the most recent live session, and wakes the UI only when the file changes.

```bash
cargo run --release --manifest-path examples/lista-fixa-cockpit/Cargo.toml
```

`--demo` shows a sample session; `--demo --layout N` (1 to 8) opens it in one layout.

## Inside the Claude Desktop

The Claude Desktop side panel runs only the app's elements, but its built-in browser (the Browser pane) runs RavenRS on the web. Build the page once, start the server, and open it there:

```bash
cargo xtask web lista-fixa-cockpit
```

```bash
cargo run --release --manifest-path examples/lista-fixa-cockpit/Cargo.toml -- --serve
```

Then open `http://127.0.0.1:4873` in the Browser pane: ask Claude to "open http://127.0.0.1:4873 in the browser pane", or use the `lista-fixa-cockpit-web` entry of `.claude/launch.json` with `preview_start`, which runs both the server and the pane.

- `--serve [port]` (default 4873) serves `web/` and, at `/sessao.json`, the most recent live session of `~/.claude/lista-fixa/cockpit` by the same rule as the native app (`null` when there is none). `--web <folder>` serves another page folder; a folder argument changes where the snapshots are read.
- It listens on `127.0.0.1` only, refuses any other address, and answers only requests whose `Host` is this computer, so a page elsewhere cannot read the session through DNS rebinding.
- The page asks for `/sessao.json` once a second, riding on the cockpit's own one-second redraw: no timer of its own, and the UI is woken only when the snapshot changes. If the server stops, the last snapshot stays on screen and the page keeps trying.
- `http://127.0.0.1:4873/?demo` shows the sample session without the mod.
- Keys 1 to 8 work once the canvas has focus (click it). On the web the chosen layout is not kept between visits yet.

## Layouts

Picked in the bar on top or with the keys 1 to 8; the choice is kept in `~/.claude/lista-fixa/cockpit-layout`.

1. **Cockpit**: lap, shift lights for the context, a circuit generated from the task list (one sector per task; long or risky tasks become chicanes), sector times, telemetry and the pit radio.
2. **Linha do tempo**, 3. **Foco no agora** (`Chart` `RadialBar`), 4. **Compacto**, 5. **Tempo** (`Timeline`), 6. **Painel de bordo** (`Stat`), 7. **Checklist**, 8. **Zen**.

## RavenRS only

Everything uses RavenRS components and theme tokens. What RavenRS does not have yet lives in `src/provisorio.rs` and `src/pista.rs`, each marked with the issue that replaces it: #1114 LedBar, #1115 ParticleField, #1120 TrackMap. Workarounds are marked too: #1117 Timeline, #1118 RadialBar, #1119 SegmentedControl, #1121–#1125.
