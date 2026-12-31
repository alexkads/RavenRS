---
name: ravenrs-video
description: Makes videos from a prompt with ravenrs-effects-video-cli, the RavenRS video tool that drives the EffectCraft engine over MCP. Use when someone asks for a video, a title card or vignette, an intro, a slideshow of photos or a vintage slide projector gallery, wants to change the style, music or a slide of one, wants to register the video MCP server in Claude Code, Claude Desktop or Cursor, or mentions ravenrs-effects-video-cli, EffectCraft, effectcraft-cli or the projector.
---

# Videos with ravenrs-effects-video-cli

`ravenrs-effects-video-cli` makes videos with the EffectCraft engine, embedded in it as the `ravenrs-effects` crate (from the fork alexkads/effectcraft): nothing else to install. Everything goes through MCP: the CLI can run the AI loop itself, or serve the engine's tools to any assistant.

## Before anything

```bash
ravenrs-effects-video-cli doctor
```

It says the embedded engine's version and how many commands and effects it has, whether `claude` is installed and logged in, which local models there are, and whether the open EffectCraft window can be driven (`--window`, the only thing that needs the app's `effectcraft-cli`). Exit code 2 means `RAVENRS_EFFECTCRAFT_CLI` names a program that is not there.

## Register the MCP server

```bash
claude mcp add ravenrs-effects -- ravenrs-effects-video-cli mcp --workdir ~/Videos/ravenrs
```

The engine reads and writes only inside `--workdir`. A path outside it is refused: say so to the person, do not try another path.

What the server offers:

| Kind | Name | For |
|---|---|---|
| tool | every tool of the engine's MCP server | `command_run`, `command_batch`, `batch`, `add_keyframe`, `add_effect`, `render_preview`, `save_project`, `undo`… |
| tool | `title` | a title card in one call: background, title coming in, an effect, a subtitle |
| tool | `projector_gallery` | the vintage slide projector from a folder of photos, with no AI |
| tool | `projector_style`, `projector_burn` | change only the colour, or burn one slide |
| tool | `export`, `check_video` | render the MP4, then check the file itself: duration, size, fps, sound, contact sheet, and the ruler of a finished video (flashes, loudness, peak, still picture), answered as an error naming the measure that failed |
| tool | `make_video` | the whole request in one call, with the local model |
| prompt | `projetor_vintage`, `ajustar_estilo`, `trocar_trilha` | ready requests any MCP client lists |
| resource | `ravenrs-effects://receitas` | recipes and pitfalls of the engine: read it first |

Rules: name layers when creating them, look at the result with `render_preview` (`times` gives several moments in one picture), and never say a video is ready before `check_video`.

## From the terminal

```bash
ravenrs-effects-video-cli prompt "vinheta de 5 s, fundo azul, título 'Olá' entrando pela esquerda com glow" --out ola.mp4
ravenrs-effects-video-cli projector ./fotos --out galeria.mp4 --style desbotado --seconds 5 --burn-last
```

`--engine local` (the default) needs no network. `--engine claude` uses the person's own Claude login, only by their choice, with `--budget-usd` as the limit.
