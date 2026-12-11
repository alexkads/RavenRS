# RavenRS Effects Video (REV)

Makes videos from a prompt with the EffectCraft engine (`effectcraft-cli`, from the fork [alexkads/effectcraft](https://github.com/alexkads/effectcraft)), driven over MCP in both directions:

- **It takes prompts.** `prompt "<texto>"` runs an agent that calls the engine's tools turn by turn, shows each tool, the turn and the cost, then renders the video and checks the file before saying it is ready.
- **It offers prompts.** `mcp` is an MCP server for any assistant (Claude Code, Claude Desktop, Cursor, a local model): every tool of the engine, the tools of this crate, ready prompts and resources.
- **It is a library.** `Agent::prompt(texto, projeto)`, with progress events and cancelling, is what the CLI uses and what an app (the VintageLightbox Projection screen, next) calls without starting another program of its own.

It also builds the **vintage slide projector**: a folder of photos becomes a session of slides on an old carousel projector, with no AI and the same video every time.

## Role

The engine does the compositing, the effects and the encoding (MP4 H.264, Lottie and the rest, in pure Rust). This crate is what RavenRS adds around it: finding it, confining it to one folder, the agent loop with a local model or the Claude CLI, the projector's model and sound, the high-level tools that save turns, and the checks of the final file. Phase 2 of #1277 brings the engine itself into `crates/ravenrs-effects` through `scripts/storytold`, and this CLI then runs it in its own process.

## Install

```bash
git clone https://github.com/alexkads/effectcraft ~/Projects/effectcraft
cargo build --release -p effectcraft-cli --manifest-path ~/Projects/effectcraft/Cargo.toml
cargo install --path tools/ravenrs-effects-video-cli
ravenrs-effects-video-cli doctor
```

`doctor` looks for the engine in `RAVENRS_EFFECTCRAFT_CLI`, then `PATH`, then `~/Projects/effectcraft/target/release`, then `/Applications/EffectCraft.app`, and says its version. It also says whether `claude` is installed and logged in and which local models there are. When the engine is missing, `doctor` and `prompt` list the places they tried, say how to build it and exit with 2.

## Commands

| Command | What it does |
|---|---|
| `prompt "<texto>" --out video.mp4 [--size 1280x720] [--fps 30] [--duration 5] [--lottie] [--engine local\|claude] [--model M] [--max-turns 40] [--budget-usd 1] [--workdir DIR]` | The agent edits `video.ecproj`; then the CLI renders `video.mp4`, checks it and draws `video.frames.png`; with `--lottie` it exports `video.json` and prints the export's warnings and what `ravenrs-lottie` does not draw. |
| `mcp [--workdir DIR] [--project P.ecproj] [--autosave] [--allow-scripts]` | The MCP server on stdio. With `--allow-scripts`, `run_script` runs JavaScript in the engine, held to the folder like everything else: each command the script runs is checked, and its files are read and written only inside the folder (it needs the fork's `--automation-allow-scripts`). Without it, `run_script` says how to turn it on. |
| `projector <pasta> --out galeria.mp4 [--style quente\|desbotado\|prata] [--seconds 5] [--order nome\|data\|aleatória] [--format 16:9\|9:16\|1:1] [--burn-last] [--music trilha.mp3] [--captions legendas.csv] [--lens] [--dust] [--gpu] [--workdir DIR]` | The projector gallery, rendered, with its project and contact sheet. |
| `render <projeto.ecproj> --out x.mp4 [--gpu]` | Renders a project, with no AI. |
| `frames <projeto.ecproj> --times 0,1,2 --out folha.png` | A contact sheet of a project. |
| `check <video.mp4>` | Duration, size, fps and sound read from the MP4, and a contact sheet drawn from the file. |
| `doctor` | What is installed, as above. |
| `--self-test`, `--versao` | The tool testing itself with no window; its version. |

The engine reads and writes only inside the working folder (`--workdir`; by default the folder of `--out`). A path outside it is refused by the engine, and the CLI shows the refusal without trying another path.

## The brains

| `--engine` | What thinks | Network | Cost |
|---|---|---|---|---|
| `local` (default) | A local model of `ravenrs-ai`: `--model qwen3-1.7b-q4`, `lfm3-1.7b-q4`…, or the first installed. Models are looked for in `RAVENRS_AI_MODELS`, `FF_AI_MODELS`, `~/.ravenrs-effects-video-cli/modelos` and `~/.raven-financas/modelos`. | none | none |
| `claude` | The Claude CLI of the computer, with the person's own login, only by explicit choice. It runs with `--mcp-config` pointing at `ravenrs-effects-video-cli mcp` and `--strict-mcp-config`, `--allowedTools mcp__ravenrs-effects__*` and the built-in tools denied, so it reaches only the engine. | yes | `--budget-usd` (1 by default) |

Without `claude` installed or logged in, `--engine claude` is refused before anything runs, spending nothing. Past the budget the run stops, says so and writes no MP4. Past `--max-turns` it stops, says at which step, and leaves the project as it was. A Claude CLI whose `--help` does not list `--max-turns` runs without it, and the budget is the limit (the run says so).

A small local model chooses one tool well but does not chain fifteen, so it is offered few tools, chosen by what the project has: on an empty project, `titulo` (a whole title card in one call) and `comando`; on a projector gallery, `estilo` and `queimar`; with a composition, `efeito`, `propriedade` and `conferir`; and always `pronto`.

## The MCP server

```bash
claude mcp add ravenrs-effects -- ravenrs-effects-video-cli mcp --workdir ~/Videos/ravenrs
```

| Kind | Names |
|---|---|
| Tools of the engine, passed through as they are | the 28 of `effectcraft-cli mcp`: `command_list`, `describe_command`, `command_run`, `command_batch`, `batch` (with `$N` and one undo), `get_layer`, `get_property`, `set_property`, `add_keyframe`, `add_effect`, `list_effects`, `list_fonts`, `render_frame`, `render_preview`, `save_project`, `undo`, `history`… |
| Tools of this crate | `title`, `projector_gallery`, `projector_style`, `projector_burn`, `export`, `check_video`, `make_video`, `brand`, `lower_third`, `logo_reveal` |
| Prompts | `projetor_vintage` (pasta, estilo, segundos), `ajustar_estilo` (estilo), `trocar_trilha` (arquivo), `terco_inferior` (nome, funcao, video), `abertura_de_canal` (canal, cor), `slideshow` (pasta, legendas) |
| Resources | `ravenrs-effects://receitas` (recipes and pitfalls of the engine), `ravenrs-effects://projeto` (the open project), `ravenrs-effects://previa` (the last preview drawn), `ravenrs-effects://efeitos` (every effect with its parameters, 308 in v0.26.0), `ravenrs-effects://comandos` (every command with its parameters) |

**Ready pieces.** `lower_third` and `logo_reveal` start a new project from the engine's own templates (`lower-third`, `logo-reveal`; this replaces the open project, as New Project from Template does) and fill their fields in one call; with `over`, the piece goes over a video or photo of the folder and the template's preview background goes away. With a logo picture, the picture takes the place of the template's shape and follows its animation as its child. `brand {colors, font, logo}` keeps the brand in `marca.json` in the working folder (the logo relative to it); the pieces use it when the request does not say.

**Formats.** `export {out, format}` writes `mp4` (H.264 with sound, the default), `prores` (MOV), `webm`, `gif`, `png` (a folder with `quadro_00000.png`…) or `lottie` (vector JSON; what is not vector is left out with a warning).

`command_list` through this server gives every command of the engine in use (768 in v0.26.0); a test fails if one is missing.

**Long renders.** A `tools/call` that renders (`export`, `projector_gallery` with `out`, or the engine's own `command_run renderQueue.render`) and carries `_meta.progressToken` gets `notifications/progress` while it runs, as the engine sends them ("Rendering item 1 of 1: frame 30 of 240"). A `notifications/cancelled` with its `requestId` stops it at the next batch of frames: the engine removes the half-written MP4, no answer is sent for that request, and the server goes on answering (requests that came meanwhile are answered after). `render` and `projector` show the same progress on one line of the terminal.

## The vintage projector

| Piece | How it looks | Made with |
|---|---|---|
| Change of slide | 0.25 s of dark with the clack, the slide comes in sideways, passes a little and settles in 0.3 s | keyframes of `transform/position` and `transform/opacity` |
| Focus | comes in out of focus and focuses in 0.42 s; every third slide the focus is touched again | `Camera Lens Blur` with keyframes |
| Light | the lamp flickers (about ±2%), the corners fall off | `Exposure` with `wiggle`, `Vignette` |
| Film | animated grain | `Add Grain` (Vintage 8mm) |
| Colour | `quente`, `desbotado` (blacks lifted, pulling to magenta), `prata` (black and white), on one adjustment layer `Cor (…)` that `projector_style` swaps in one undo step | `Photo Filter`, `Curves`, `Hue/Saturation`, `Black & White` |
| Mount | rounded corners with a soft edge; a photo held upright is projected upright (EXIF orientation applied) | mask with roundness and feather |
| Shake | a tenth of a degree | `wiggle` on rotation |
| The end | `--burn-last` or `projector_burn`: the slide jams and burns | `Film Burn` |
| Sound | the clack at each change, the fan underneath, music 12 dB down that ducks 10 dB more under each clack and comes back once the slide is in | a WAV calculated by this crate (`sound.rs`); the engine only makes `Tone`; the ducking is keyframes of `audio/levels` (the engine's `Compressor` has no side-chain) |
| Captions | `--captions legendas.csv`: each photo's caption in light type under its slide, fading in once it settles; the slides step back a little to leave the band for it | one text layer per caption (`Legenda N`) |
| Lens | `--lens`: the picture bulges a little toward the corners | `Optics Compensation` on the light |
| Dust | `--dust`: specks and a hair or two on each slide, going where the slide goes and blurred with it | `Film Dust` (from the fork) on each slide, held still |

![A gallery of six photos, one every 0.8 s](docs/projetor-inteiro.jpg)

Two changes, frame by frame: the clack, the dark, the slide coming in out of focus and settling, and a photo held upright projected upright.

![Two changes of slide, frame by frame](docs/projetor-trocas.jpg)

The captions file has one line per photo, its file name (with or without the extension, any case) and its caption: `foto,legenda` as a header is optional, quotes hold commas, and a file saved with `;` (a spreadsheet in Portuguese) is read as such. A caption naming no photo of the folder is refused before anything is built.

![Captions under their slides, with the lens, faded](docs/projetor-legendas.jpg)

Photos are reduced to the size of the video (proxies in `.projetor/` of the working folder), so a hundred photos do not weigh as a hundred originals.

![Dust and a hair on a slide](docs/projetor-poeira.jpg)

Gap, followed up: the wall, screen or 3D room (#1278).

## Measured

On a MacBook (Apple silicon), engine v0.26.0 on the CPU, 10/12/2026:

| What | Turns | Time | Cost | Result |
|---|---|---|---|---|---|
| `prompt "vinheta de 5 s, fundo azul, título 'Olá' entrando pela esquerda com glow"`, `--engine local` (LFM3 1.7B) | 4 (`titulo`, `conferir` twice, `pronto`) | 15.6 s | 0 | 5.00 s, 1280x720, 30 fps, checked |
| the same, `--engine claude` (Sonnet) | 11 | 18.6 s | US$ 0.19 | 5.00 s, 1280x720, 30 fps, checked |
| the same, local, before the high-level tools | 12 (stopped) | 43 s | 0 | refused at `--max-turns`, no MP4 |
| `projector` of 6 photos, 3 s each, `--burn-last` | — | 15.1 s | 0 | 19.52 s, 468 frames, with sound |

The projector renders at about 30 frames a second on the CPU: 100 photos of 5 s (8.75 min) take about 7 min.

### Ten briefs

On the same Mac, 11/12/2026, `prompt "<brief>" --max-turns 40`, 1280x720, 30 fps. Each cell: turns, time, cost, and whether the contact sheet shows what the brief asked (colour, words, how they come in). Every MP4 written passed `check_video`.

| # | Brief | Sonnet (`--engine claude`) | LFM3 1.7B (`--engine local`) | Qwen3 1.7B (`--engine local`) |
|---|---|---|---|---|
| 1 | vinheta de 5 s, fundo azul, título 'Olá' entrando pela esquerda com glow | 6, 13.8 s, US$ 0.16, yes | 4, 14 s, yes | 4, 18 s, yes |
| 2 | abertura de 4 s com fundo preto e o texto 'Canal do Alex' aparecendo devagar no centro | 8, 18.1 s, US$ 0.14, yes | 24, 143 s, no: a stray "Text" layer | 5, 18 s, partly: black, but slides in instead of fading |
| 3 | vinheta de 5 s, fundo laranja, título 'Promoção' no centro e o subtítulo 'só hoje' embaixo | 18, 25.1 s, US$ 0.19, yes | stopped at 40 turns, 411 s, no MP4 | 4, 14 s, partly: no subtitle |
| 4 | 3 s, fundo verde escuro, texto 'Gramado' em branco descendo do alto até o centro | 8, 13.8 s, US$ 0.13, yes | stopped at 40 turns, 313 s, no MP4 | 4, 17 s, partly: fades in, does not come down |
| 5 | vinheta de 6 s com fundo roxo e o título 'Festa' girando ao entrar | 15, 23.8 s, US$ 0.17, yes | 7, 21 s, partly: slides in, does not spin | 7, 26 s, partly: slides in, does not spin |
| 6 | 5 s, fundo branco, título 'Recordar Fotos' em preto com sombra | 12, 17.5 s, US$ 0.15, yes | 4, 13 s, no: writes "preto com sombra", no title | 4, 14 s, no: white only, no title (it asked for a "Sombra" effect) |
| 7 | 4 s, fundo vermelho, texto 'Inscreva-se' crescendo do zero até o tamanho normal | 10, 18.1 s, US$ 0.15, yes | stopped at 40 turns, 982 s, no MP4 | 7, 26 s, partly: slides in, does not grow |
| 8 | vinheta de 5 s, fundo cinza, título 'Memórias' desfocado entrando em foco | 12, 18.1 s, US$ 0.16, yes | stopped at 40 turns, 703 s, no MP4 | 4, 14 s, partly: glows, does not come into focus |
| 9 | 5 s, fundo amarelo, 'Natal' no alto e '2026' embaixo, um entrando depois do outro | 10, 17.3 s, US$ 0.15, yes | stopped at 40 turns, 303 s, no MP4 | 7, 25 s, yes |
| 10 | 3 s, fundo azul-marinho, título 'Fim' com um brilho que pulsa | 12, 21.5 s, US$ 0.17, yes | 4, 15 s, no: a stray word "pulsa" | 4, 17 s, partly: bright blue, the glow does not pulse |
| | **Total** | **10 MP4, 10 faithful; 111 turns, 3.1 min, US$ 1.57** | **5 MP4, 1 faithful; 49 min, US$ 0** | **10 MP4, 2 faithful, the right colour in 9; 50 turns, 3.1 min, US$ 0** |

Qwen3 1.7B ran after the two fixes below, so its videos have the length the brief asks for.

What it showed:

- Sonnet does it every time, at about US$ 0.16 and 19 s a brief.
- LFM3 1.7B is good only for what `titulo` does in one call (briefs 1 and 10 in 4 turns); past that it loops on `efeito` or `propriedade` until `--max-turns`, or leaves stray text layers. The local model stays for the projector and the short titles; anything else goes to Claude.
- Qwen3 1.7B is the better local model: one `titulo` call and an MP4 every time, in about 19 s, the same as Sonnet. It gets the words and the colour right, but not the motion past what `titulo` does (spin, grow, focus, pulse), and gives up on `efeito` after a few tries instead of looping.
- Qwen3 writes the background as `fundoo`, `fundocor` or `fundido` in 7 of 10 briefs. `titulo` used to drop the unknown argument and fall back to blue, so only brief 1 came out right; refused, the model did not fix it and answered `pronto` with nothing made. A local tool now reads an argument that starts like exactly one of its own (4 letters) as that one, and refuses anything else with the right names.
- The Sonnet and LFM3 runs made 5 s videos: `prompt` took the length from `--duration` (5 by default), not from the brief, so the 3, 4 and 6 s briefs came out at 5 s. `prompt` now reads it from the brief ("3 s", "4 segundos") when `--duration` is not given.

### On the GPU

`projector` of 6 photos (3000x2000), 3 s each, `--burn-last --dust --lens`, 19.52 s at 1280x720, twice each, alternating:

| | Render |
|---|---|
| CPU | 16.7 s, 16.8 s |
| `--gpu` | 19.0 s, 19.1 s |

`--gpu` is about 14% slower here: `Camera Lens Blur` (the focus) and `Film Dust` run on the CPU, so each frame goes to the GPU and back. It stays off by default.


## As a library

```rust
use ravenrs_effects_video_cli::{Agent, Brain, Cancel, Progress, Project};

let project = Project::new("/videos", "/videos/galeria.ecproj");
let cancel = Cancel::new(); // cancel.cancel() from another thread stops it between turns
let outcome = Agent::new(Brain::Local { model: None })
    .prompt_watching("deixa desbotado e o último slide queima", &project, &cancel, &mut |p: &Progress| println!("{p:?}"))?;
```

A render with a progress bar and a Cancel button, as the Projection screen does:

```rust
use ravenrs_effects_video_cli::engine::{Advance, EngineError, Session, Watch};

let mut session = Session::start(&engine, "/videos".as_ref(), false)?;
session.open("/videos/galeria.ecproj".as_ref())?;
let mut stop = || cancel.is_cancelled();
let mut bar = |a: &Advance| println!("{:?} {}", a.fraction(), a.message);
match session.render_mp4_watching(Some("Projetor"), "/videos/galeria.mp4".as_ref(), Some(&mut Watch { cancelled: &mut stop, advance: &mut bar })) {
    Err(EngineError::Cancelled) => { /* no galeria.mp4 is left, and the session renders again */ }
    other => { other?; }
}
```

A request that does not finish (cancelled, out of turns, over budget, failed) leaves the project file as it was before it.

## Tested

`tests/suite` proves, against the real engine (each test passes saying why when the engine is not installed):

- the projector: one slide and one change per photo, `20 × (seconds + 0.25)` long, the same MP4 byte for byte twice; the clack peaking within one frame of each change; dark between slides; the Laplacian variance lower 0.05 s after a change than 0.6 s after; the brightness flickering within ±8%; a photo with EXIF orientation 6 projected upright, whole and unstretched;
- captions: the CSV read with quotes, `;` and a byte-order mark; each caption's letters in the frame under its slide only (the same frame with its layer on and off), and a caption with no photo refused; the music at its level between clacks, 10 dB down under one and back after, and the lens on the light;
- the agent: "deixa desbotado e o último slide queima" with a recorded model gives the steps in order, changes the style and puts `Film Burn` on the last slide only, keeping the same slide layers; cancelling and running out of turns leave the project as it was;
- the MCP server: the same commands as `effectcraft-cli` (all of them), the prompts with their arguments, the resources, and a path outside the folder refused;
- the Claude brain through `fake/claude.rs`, a CLI that reads `--mcp-config` and calls the real server as the real one does: the steps as they happen, the cost, the video checked; refused before running when logged out or missing; stopped past the budget with no MP4;
- `doctor` and `prompt` without the engine: the places tried and exit code 2;
- the pieces: a colour that is not `#rrggbb` refused; the brand kept and given back; the lower third with its name, line and the brand's colour over a photo, the preview background gone; the logo reveal with the brand's picture, which follows the hidden shape and shows above the name at the end; every format of `export` written; the resources with every effect and command of the engine; the new prompts;
- long renders: through `mcp`, an `export` with a progress token gets growing `notifications/progress` and then its answer; one cancelled mid-render gets no answer, leaves no MP4, and a `ping` sent after it is answered; through the library, `render_mp4_watching` cancelled gives `Cancelled`, leaves no file, and the same session renders again.

The real Claude runs only when asked: `RAVENRS_EFFECTS_CLAUDE=1 cargo nextest run`, logged in.
