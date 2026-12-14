# lista-fixa · cockpit

The F1 cockpit of a Claude Code session, drawn on the GPU by RavenRS. The [lista-fixa](https://github.com/alexkads/claude-lista-fixa) mod writes a snapshot of the session to `~/.claude/lista-fixa/cockpit/<session>.json` whenever it changes; this app watches that folder, shows the most recent live session, and wakes the UI only when the file changes.

```bash
cargo run --release --manifest-path examples/lista-fixa-cockpit/Cargo.toml
```

The window follows the session on screen in the Claude Desktop (#1187): the mod writes `cockpit/atual.json` (`{"versao":1,"sessao":"<id>"}`) whenever a session gains the screen and when the Cockpit button is clicked, and the window switches to that session within a second. `--sessao <id>` picks the first session shown, until `atual.json` changes; without either, the window shows the most recent live session. An `atual.json` of another version, with an id that could leave the folder, or gone, switches nothing. `--demo` shows a sample session; `--demo --layout N` (1 to 8) opens it in one layout. `--versao` prints the app's version.

## Installed as a macOS app

The app has the installer every RavenRS app has (`install.cmd`, made from `crates/ravenrs-app-update/install.cmd.in`). It compiles the code of the main branch on this computer and puts **Lista Fixa Cockpit** in `/Applications` (or `~/Applications`), with its icon (`assets/`) and the bundle id `dev.ravenrs.lista-fixa-cockpit` (#1185):

```bash
sh examples/lista-fixa-cockpit/install.cmd
```

The Cockpit button of the lista-fixa mod opens it on its own session:

```bash
open -a "Lista Fixa Cockpit" --args --sessao <id>
```

- Without `--sessao`, the window shows the session `atual.json` points to, or the most recent live one.
- An id that could leave the folder (`../`, `/`, a dot) is refused, and the window falls back to the most recent session. The value of `--sessao` never becomes the snapshot folder.
- macOS sends the arguments only to a new copy: with the app already open, `open -a` brings it to the front. The window still changes session, because it follows `atual.json`, which the mod writes before calling `open`.
- `LC_FONTE` installs from another `.tar.gz` of the code (a branch, say), `LC_DESTINO` from another folder; the rest of the options are at the top of `install.cmd`.

## Inside the Claude Desktop

The Claude Desktop side panel runs only the app's elements, but its built-in browser (the Browser pane) runs RavenRS on the web. The page is plain files: any static server serves it, and it reads the session's snapshot straight from the mod's folder (#1183).

1. Build the page once (and again after each change):

   ```bash
   cargo xtask web lista-fixa-cockpit
   ```

2. Link the mod's folder into the page, so the server reaches the snapshots at `/cockpit/<id>.json`:

   ```bash
   ln -s ~/.claude/lista-fixa/cockpit examples/lista-fixa-cockpit/web/cockpit
   ```

3. Serve `web/` with any static server, on this computer only:

   ```bash
   python3 -m http.server 4873 --bind 127.0.0.1 --directory examples/lista-fixa-cockpit/web
   ```

Then open it in the Browser pane:

- `http://127.0.0.1:4873/?sessao=<id>` shows that session: the page reads `/cockpit/<id>.json`. The id is the name of the file the mod writes, the Claude Code session id.
- `http://127.0.0.1:4873/` shows the session `cockpit/atual.json` points to (`{"versao":1,"sessao":"<id>"}`, written by the mod), and switches when the file changes, without reloading.
- `http://127.0.0.1:4873/?demo` shows the sample session without the mod.
- An id that could leave the folder (`../`, `/`, a dot) is ignored, and the page falls back to `atual.json`. A missing file (404) or one that is not a snapshot of the mod shows "Sem sinal do carro". If the server stops, the last snapshot stays on screen and the page keeps trying.
- The page asks for the snapshot once a second, with no cache, riding on the cockpit's own one-second redraw: no timer of its own, and the UI is woken only when the snapshot changes.
- Keys 1 to 8 work once the canvas has focus (click it). On the web the chosen layout is not kept between visits yet.

`.claude/launch.json` has `lista-fixa-cockpit-web`, which serves the page the same way on port 4875 for `preview_start`, so it does not take the port of an installed server. The `web/cockpit` link is ignored by git: each one makes their own.

## Layouts

Picked in the bar on top or with the keys 1 to 8; the choice is kept in `~/.claude/lista-fixa/cockpit-layout`.

1. **Cockpit**: lap, shift lights for the context (`LedBar`, blinking when critical), the session's circuit (`TrackMap`: one sector per task, long or risky tasks become chicanes, the car where the work is, flags by health, the pit lane when the radio calls the box, a chase camera and a tilted view), sector times (`ListItem` with the sector's tag and the time in its color), telemetry and the pit radio.
2. **Linha do tempo**, 3. **Foco no agora** (`Chart` `RadialBar` from 0 to the number of tasks), 4. **Compacto** (numbered tags), 5. **Tempo** (`Timeline` in hours and minutes, fitted to the panel, planned tasks dashed), 6. **Painel de bordo** (`Speedometer` for the context and the pace), 7. **Checklist**, 8. **Zen** (`ParticleField` dust that answers the pointer).

The window is 400 pt wide, opens against the right edge of the screen and stays on top of the others; the pin button in the bar lets it go and takes it back (`WindowOptions::always_on_top`, `anchor`, `BuildCx::window_pin`).

Every layout scrolls up and down when the window is too short for it, with the layout bar fixed on top (#1190). A new snapshot of the same session keeps the place; another layout or another session starts at the top. The wheel over the circuit scrolls too, until the circuit is zoomed.

Every layout takes the width of the window it is in, from the 400 pt companion window to a browser tab or a whole screen. From 720 wide, the Cockpit, Foco no agora and Painel de bordo use two columns (four cards in a row on the Painel), the circuit grows with its column (150 to 360 tall) and the Zen dust fills the window. The width where the columns change is a value of the example until the theme has breakpoint tokens (#1179).

## RavenRS only

Everything uses RavenRS components and theme tokens, with no color of its own and nothing painted by hand. The pieces it once drew itself became components of the library: `LedBar` (#1114), `ParticleField` (#1115), `TrackMap` (#1120), `Speedometer` (#1133), and the options it lacked went into `Timeline` (#1117), `RadialBar` (#1118), `SegmentedControl` (#1119), `ListItem` (#1121), `WindowOptions` (#1116) and `background`/`grow` (#1125).
