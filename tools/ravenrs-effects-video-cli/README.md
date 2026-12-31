# RavenRS Effects Video (REV)

Makes videos from a prompt with the EffectCraft engine, embedded in this program as [`ravenrs-effects`](../../crates/ravenrs-effects) (converted from the fork [alexkads/effectcraft](https://github.com/alexkads/effectcraft), #1283), driven over MCP in both directions:

- **It takes prompts.** `prompt "<texto>"` runs an agent that calls the engine's tools turn by turn, shows each tool, the turn and the cost, then renders the video and checks the file before saying it is ready.
- **It offers prompts.** `mcp` is an MCP server for any assistant (Claude Code, Claude Desktop, Cursor, a local model): every tool of the engine, the tools of this crate, ready prompts and resources.
- **It is a library.** `Agent::prompt(texto, projeto)`, with progress events and cancelling, is what the CLI uses and what an app (the VintageLightbox Projection screen, next) calls without starting another program of its own.

It also builds the **vintage slide projector**: a folder of photos becomes a session of slides on an old carousel projector, with no AI and the same video every time.

## Role

The engine does the compositing, the effects and the encoding (MP4 H.264, Lottie and the rest, in pure Rust). This crate is what RavenRS adds around it: confining it to one folder, the agent loop with a local model or the Claude CLI, the projector's model and sound, the high-level tools that save turns, and the checks of the final file. The engine runs in this program's own process, on a thread of its own, and talks the same MCP lines a child process would (#1283): there is nothing else to install.

## Install

```bash
cargo install --path tools/ravenrs-effects-video-cli
ravenrs-effects-video-cli doctor
```

`doctor` says the embedded engine's version and how many commands and effects it has. It also says whether `claude` is installed and logged in, which local models there are, and whether the open window (`--window`) can be driven: only that needs the EffectCraft app's `effectcraft-cli`, looked for in `RAVENRS_EFFECTCRAFT_CLI`, then `PATH`, then `~/Projects/effectcraft/target/release`, then `/Applications/EffectCraft.app`.

`RAVENRS_EFFECTCRAFT_CLI` set to an `effectcraft-cli` makes every session run that program instead of the embedded engine (to compare the two, or to try a newer fork). Set to a program that is not there, `doctor` and `prompt` say so and exit with 2. `--gpu` (and `Start { gpu: true }` for a library) attaches the engine's own GPU compositor to the embedded session: wgpu, so Metal on a Mac, Vulkan or Direct3D 12 elsewhere. It prints the adapter, and at the end how many frames the GPU rendered (`Session::gpu`); with no usable adapter it says why and renders on the CPU. A program engine gets `--gpu` passed on.

## Commands

| Command | What it does |
|---|---|
| `prompt "<texto>" --out video.mp4 [--size 1280x720] [--fps 30] [--duration 5] [--lottie] [--engine local\|claude] [--model M] [--max-turns 40] [--budget-usd 1] [--workdir DIR] [--window]` | The agent edits `video.ecproj`; then the CLI renders `video.mp4`, checks it and draws `video.frames.png`; with `--lottie` it exports `video.json` and prints the export's warnings and what `ravenrs-lottie` does not draw. |
| `mcp [--workdir DIR] [--project P.ecproj] [--autosave] [--allow-scripts] [--window]` | The MCP server on stdio. With `--allow-scripts`, `run_script` runs JavaScript in the engine, held to the folder like everything else: each command the script runs is checked, and its files are read and written only inside the folder (it needs the fork's `--automation-allow-scripts`). Without it, `run_script` says how to turn it on. |
| `projector <pasta> --out galeria.mp4 [--style quente\|desbotado\|prata] [--seconds 5] [--order nome\|data\|aleatória] [--format 16:9\|9:16\|4:5\|1:1] [--burn-last] [--music trilha.mp3] [--captions legendas.csv] [--lens] [--dust] [--no-grain] [--wall escuro\|parede\|tela\|sala-3d] [--gpu] [--window] [--workdir DIR]` | The projector gallery, rendered, with its project and contact sheet. |
| `projector --template modelo.ecproj [--style …] [--seconds 5] [--format …] [--burn-last] [--lens] [--dust] [--no-grain] [--wall …]` | The gallery as a template to open in EffectCraft, with grey slides to replace and no file named ([below](#the-template)). |
| `storyboard <cenas.json> --out video.mp4 [--workdir DIR] [--window]` | Scenes in order, each a title over a colour or a photo, joined by a dissolve; rendered and checked ([below](#the-storyboard)). |
| `render <projeto.ecproj> --out x.mp4 [--gpu]` | Renders a project, with no AI. |
| `frames <projeto.ecproj> --times 0,1,2 --out folha.png` | A contact sheet of a project. |
| `check <video.mp4> [--flashes 3] [--lufs -15..-13] [--peak -1] [--still 1.5] [--sub-bass 45] [--silent] [--json]` | Duration, size, fps and sound read from the MP4, a contact sheet drawn from the file, and each measure of the finished video against the ruler; exit code 1 when one is refused ([below](#the-ruler-of-a-finished-video)). |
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
| Tools of this crate | `title`, `storyboard`, `projector_gallery`, `projector_style`, `projector_burn`, `export`, `check_video`, `make_video`, `brand`, `lower_third`, `logo_reveal` |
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
| Wall | `--wall escuro` (the default): into the dark. `parede`: on plaster, whose grain shows in the picture, the lamp's spill lighting it around the slide and in the dark between two. `tela`: a grey projection screen a little bigger than the slide, with the beads of its cloth. `sala-3d`: the room seen from the side, the gallery on its back wall in perspective, the floor, the spill | `Fractal Noise` multiplied over the picture, `Gradient Ramp` for the spill, a masked solid for the screen; for the room a composition `Sala` with the gallery as a 3D layer added onto a 3D wall and floor and a 35 mm camera. The room is what renders then; `projector_style` and `projector_burn` still change the gallery |

![A gallery of six photos, one every 0.8 s](docs/projetor-inteiro.jpg)

Two changes, frame by frame: the clack, the dark, the slide coming in out of focus and settling, and a photo held upright projected upright.

![Two changes of slide, frame by frame](docs/projetor-trocas.jpg)

The captions file has one line per photo, its file name (with or without the extension, any case) and its caption: `foto,legenda` as a header is optional, quotes hold commas, and a file saved with `;` (a spreadsheet in Portuguese) is read as such. A caption naming no photo of the folder is refused before anything is built.

![Captions under their slides, with the lens, faded](docs/projetor-legendas.jpg)

Photos are reduced to the size of the video (proxies in `.projetor/` of the working folder), so a hundred photos do not weigh as a hundred originals.

![Dust and a hair on a slide](docs/projetor-poeira.jpg)

The three walls, a slide on the left and the dark between two on the right: the plaster, the screen, the room.

![The plaster wall, the screen and the 3D room](docs/projetor-paredes.jpg)

### The template

`modelos/projetor-vintage.ecproj` is the gallery to open in EffectCraft and make by hand: four slides of 3:2 (`Foto 1 (troque)`… grey solids, so the project names no file and opens on any computer) with every movement, focus, mount, dust, lens and the light of the gallery, and the sound as a placeholder (`Som do projetor (troque)`). Replace Layer Source (or Alt-drag a photo onto a slide) puts a photo in its place, keeping all the rest. `projector --template` makes it again with other choices (`--style`, `--seconds`, `--wall`…); a test opens the one in the crate and checks it names no file.

## The storyboard

`storyboard` (the MCP tool, and the command with a JSON file) builds several scenes in one call: each scene is a title card (its words coming in, an effect on them) over a colour or a photo of the folder, in a composition of its own (`Cena 1`, `Cena 2`…), and the composition `Storyboard` joins them in order, each dissolving in over the one before (`transition`, 0.5 s by default; 0 cuts). A model spends one turn on a video of several scenes, and each scene stays a composition to open and change.

```json
{ "width": 1280, "height": 720, "fps": 24, "transition": 0.5, "scenes": [
  { "text": "Gramado", "subtitle": "inverno de 2026", "background": "#1b2a4a", "entry": "fade", "effect": "Glow", "seconds": 3 },
  { "text": "O lago", "photo": "lago.jpg", "entry": "esquerda", "seconds": 3 },
  { "text": "Até logo", "background": "preto", "entry": "baixo", "seconds": 2.5 } ] }
```

A scene lasts at least 1 s and twice the dissolve; one too short is refused saying which, before anything is built.

A photo goes in whole, in its own proportion, never cut nor stretched; the scene's colour shows where it does not reach.

![Three scenes joined by dissolves, with photos from recordarfotos.com.br](docs/storyboard.jpg)

The pictures in this README are made from the photos on the home page of [recordarfotos.com.br](https://recordarfotos.com.br), the studio this tool was first made for.

## In the open window

`--window` (on `mcp`, `prompt`, `projector` and `storyboard`) drives the EffectCraft window that is open instead of a session without one: the changes show there as the model makes them, and the engine's `screenshot` and `ui_*` tools are listed and work. It uses plain `effectcraft-cli mcp`, which finds the window through the ArtCraft Launcher's agents channel (Settings › AI agents › *Let AI agents use Craft apps*) and starts EffectCraft when it is closed. The window's agent folders confine it, so the working folder must be inside the window's write folder (`Documents/ArtCraft/Agents/EffectCraft` by default); the session says which when it is not. With no window taking agents, the session does not fall back to running without one: it stops and says how to open it, in the engine's words. Scripts and auto-save run only without a window. A window behind others, minimized or on a sleeping display still counts: it takes the edits, and its `screenshot` says it is covered instead of sending a picture.

A test drives the window when one is open and checks the refusal when not. It ran against the open window on 11/12/2026, with the desktop app of the fork and the Launcher's switch set the way the fork's own tests set it, with no Launcher installed:

```sh
CRAFT_FLAGS=AI-MCP CRAFT_MCP_DIR=<pasta com apps.json> EFFECTCRAFT_CONFIG_DIR=<pasta com agents.json> \
  effectcraft &                       # the window, taking agents
CRAFT_FLAGS=AI-MCP CRAFT_MCP_DIR=... EFFECTCRAFT_CONFIG_DIR=... \
  ravenrs-effects-video-cli projector fotos --out g.mp4 --workdir <pasta de agentes>/galeria --window
```

The gallery was built in the window's own project (the composition `Projetor` there, 5 layers) and rendered in 5.7 s.

## Lottie

`--lottie` and `export lottie` write the composition as Lottie JSON. `ravenrs-lottie` draws its text layers now (shaped with the embedded Inter, every glyph's outline as curves, by line, justification, tracking and box), so a title exported is drawn in RavenRS too. A family other than Inter is drawn with Inter and said. `Glow` does not reach the file: Lottie has no glow, and the engine says so in the export's warnings and leaves it out.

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

The embedded engine on the GPU (#1388), MacBook Pro M2 Pro (Metal), 20/12/2026, dev profile, while another job kept the machine at a load of 10 to 16: `render` of the four-photo test gallery (4 s, 120 frames at 1920x1080), alternating, twice each:

| | Render |
|---|---|
| CPU | 11.3 s, 14.6 s |
| `--gpu` (compositor fixed to the GPU, `EFFECTCRAFT_RQ_RENDERER=gpu`) | 14.2 s, 11.9 s |
| `--gpu` (the engine measures and picks) | 15.6 s, 11.9 s |

Every frame went through the GPU (`120 quadros renderizados na GPU`), and the whole export still takes the same time: the H.264 encoder is software (about 9 s of it), and the projector's focus and dust run on the CPU. Rendering alone is faster: the export's own measurement on its first frames gives 104 ms a frame on the GPU against 214 ms on the CPU, cold, and 75 against 120 with the pipelines built. A preview frame (`render_frame`, 1280 px, PNG over the pipe) takes about 146 ms on the GPU and 181 ms on the CPU. The preview follows the project's Auto renderer: the first frames of a comp alternate between the two, CPU first, then it stays on the faster one.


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

## The ruler of a finished video

`check` is the one place a finished video is held to numbers, whatever made it (this CLI, EffectCraft by hand, Blender, Remotion, a screen recording): it decodes every frame and every sample of the file with the embedded engine, with no `ffmpeg` and no Python, prints one line per measure and fails when one is outside the ruler (#1441). The projects that make videos call it instead of each keeping a copy of a script.

```text
$ ravenrs-effects-video-cli check anuncio.mp4
ok  clarões: 0.5 por segundo no pior trecho (3.0 s); a régua aceita até 3
NÃO volume: -22.3 LUFS; a régua vai de -15 a -13
ok  pico: -3.1 dB; a régua aceita até -1
·   subgrave: 12% da energia abaixo de 60 Hz
NÃO parado por 2.4 s, a partir de 7.0 s; a régua aceita menos de 1.5 s
·   dura 15.0 s
  anuncio.frames.png
✗ o vídeo reprovou em: volume, parado
```

| Measure | How it is measured | The ruler | Option |
|---|---|---|---|
| `clarões` | linear luminance on a grid of 36 × 64 cells (64 × 36 for a wide picture), 30 times a second; a flash is a rise and a fall of 10% or more with the dark side under 80%; the count of the worst second, where a quarter of the picture reaches | 3 a second at most (WCAG 2.3.1) | `--flashes N` |
| `som` | whether the file has a sound track | it has one | `--silent` when it has none on purpose |
| `volume` | integrated loudness, ITU-R BS.1770-4 (K weighting, blocks of 400 ms, gates at −70 LUFS and −10 LU) | −15 to −13 LUFS | `--lufs MIN..MAX`, or one target with 1 LU to each side |
| `pico` | true peak, four times oversampled | −1 dB at most | `--peak dB` |
| `subgrave` | the part of the energy of the mono sound under 60 Hz, read on its spectrum, 0.73 Hz a bin (a low-pass would count much of what plays just above 60 Hz) | measured, judged only when asked | `--sub-bass %` |
| `parado` | the longest stretch whose frames differ by less than 0.0002 on average | under 1.5 s | `--still s`; 0 does not judge it |

A line starts with `ok`, `NÃO` or, for a measure the ruler does not judge, a dot. `--json` prints the facts, the measures, the ruler and each verdict as one object; the exit code is the same. The MCP tool `check_video` takes the same limits (`flashes`, `lufs`, `peak`, `still`, `sub_bass`, `silent`) and answers with `isError` and the lines that failed, still with the contact sheet. `prompt`, `storyboard`, `projector` and `make_video` make pieces, which may be silent or still on purpose: they say what the default ruler would refuse as `aviso:` lines and keep the video. A library calls `pipeline::judge_video`, or `quality::measure` and `quality::judge`.

The numbers of the default ruler are the ones of a video for the social networks. The picture is looked at 30 times a second whatever the file's rate, so the counts compare between videos.

## Tested

`tests/suite` proves, against the embedded engine (the tests that compare it with `effectcraft-cli`, or drive the open window, pass saying why when that program is not installed):

- the projector: one slide and one change per photo, `20 × (seconds + 0.25)` long, the same MP4 byte for byte twice; the clack peaking within one frame of each change; dark between slides; the Laplacian variance lower 0.05 s after a change than 0.6 s after; the brightness flickering within ±8%; a photo with EXIF orientation 6 projected upright, whole and unstretched;
- captions: the CSV read with quotes, `;` and a byte-order mark; each caption's letters in the frame under its slide only (the same frame with its layer on and off), and a caption with no photo refused; the music at its level between clacks, 10 dB down under one and back after, and the lens on the light;
- the agent: "deixa desbotado e o último slide queima" with a recorded model gives the steps in order, changes the style and puts `Film Burn` on the last slide only, keeping the same slide layers; cancelling and running out of turns leave the project as it was;
- the MCP server: the same commands as `effectcraft-cli` (all of them), the prompts with their arguments, the resources, and a path outside the folder refused;
- the Claude brain through `fake/claude.rs`, a CLI that reads `--mcp-config` and calls the real server as the real one does: the steps as they happen, the cost, the video checked; refused before running when logged out or missing; stopped past the budget with no MP4;
- with no `effectcraft-cli` on the computer (no variable, a bare `PATH`, an empty home): `doctor` says "motor embutido" with its commands and effects, and `projector` makes the gallery; `--gpu` says where it renders (on a Mac, the Metal adapter, and every frame of the video through the GPU compositor); a frame and an export of the embedded engine on the GPU match the CPU's (within the compositor's tolerance), or skip, saying why, without an adapter; a session runs in this process and refuses a path outside its folder;
- against the `effectcraft-cli` of the fork, when there is one: the same commands, and the same gallery (size, frames, length, and mean light within 1% at eight moments);
- `RAVENRS_EFFECTCRAFT_CLI` naming a program that is not there: `doctor` and `prompt` say so and exit with 2;
- the pieces: a colour that is not `#rrggbb` refused; the brand kept and given back; the lower third with its name, line and the brand's colour over a photo, the preview background gone; the logo reveal with the brand's picture, which follows the hidden shape and shows above the name at the end; every format of `export` written; the resources with every effect and command of the engine; the new prompts;
- long renders: through `mcp`, an `export` with a progress token gets growing `notifications/progress` and then its answer; one cancelled mid-render gets no answer, leaves no MP4, and a `ping` sent after it is answered; through the library, `render_mp4_watching` cancelled gives `Cancelled`, leaves no file, and the same session renders again.

- the ruler of the finished video: a tone of a known level measures that loudness and that peak, with the three cases of EBU Tech 3341 for the gates; a peak between two samples is found; black and white frame by frame is fifteen flashes a second, a cut, a fade and a lamp that trembles are none; on clips the engine renders, `check` passes the one inside the ruler with exit code 0, fails with 1 naming the flashes, the loudness, the still picture and the missing sound, takes each limit from its option, and `check_video` answers with `isError` and the contact sheet.

The real Claude runs only when asked: `RAVENRS_EFFECTS_CLAUDE=1 cargo nextest run`, logged in.
