# Receitas do motor de vídeo (EffectCraft pelo ravenrs-effects)

Resumo de `docs/agents.md` e `docs/mcp.md` do EffectCraft, para errar menos.

## Como pensar
- Tudo é comando: `command_list {filter}` acha o id, `describe_command {command}` dá os parâmetros (e o JSON Schema), `command_run {id, params}` roda. Parâmetro desconhecido é recusado com a lista dos aceitos.
- Tempos em segundos. `add_keyframe` e `set_property` com `time` usam o tempo da **camada**; passe `timeBase: "comp"` para usar o da composição. `render_frame` e `get_property` usam o da composição.
- Camadas por id, `"#n"` (de cima, a partir de 1) ou nome. Dê nome ao criar (`name`), para citar depois.
- Caminhos de propriedade vêm do `get_layer {layer, flat: true}`: `transform/position`, `transform/opacity`, `effects/#1/blurriness`.

## Receitas
| Objetivo | Chamadas |
|---|---|
| Começar | `command_run comp.new {name, width, height, frameRate, duration, background: "#000000"}` |
| Título | `command_run layer.newText {text, size, fill: "#ffffff", name}` → devolve `{layer}` |
| Fundo | `command_run layer.newSolid {name, color}` |
| Animar | `add_keyframe {layer, path: "transform/position", keys: [{time, value}, …], interpolation: "easyEase"}` |
| Efeito | `list_effects {filter}` → `add_effect {layer, effect: "Glow", values: {…}}` (devolve o caminho `effects/#n`) |
| Expressão | `set_property {layer, path, expression: "wiggle(5, 10)"}` |
| Fotos e som | `command_run file.import {paths: [...]}` → `{items}`; `command_run layer.addItem {item, time, in, out}` |
| Máscara | `command_run mask.new {layer, vertices, closed: true}`, `mask.setRoundness {layer, mask: 1, roundness}`, `masks/mask/feather` |
| Ver | `render_preview {times: [0.5, 1, 2]}` devolve uma folha de contato numa imagem só |
| Várias edições, um undo | `batch {steps: [{command, params}], label}`; `"$1.layer"` é a camada criada no passo 1 |
| Desfazer | `undo {}` ou `history {}` → `history {goto: n}` |
| Salvar | `save_project {path}` (dentro da pasta de trabalho) |
| Galeria de fotos | `projector_gallery {folder, style, seconds}`; depois `projector_style`, `projector_burn` |
| Vídeo final | `export {out}` e `check_video {path}` antes de dizer pronto. Ele mede o arquivo e responde com erro, dizendo a medida, quando reprova: clarões (até 3 por segundo), volume (-15 a -13 LUFS), pico (até -1 dB), imagem parada (menos de 1,5 s). Corrija no projeto, exporte e confira de novo |
| Peça muda ou parada de propósito | `check_video {path, silent: true, still: 0}`; os limites também se mudam: `lufs: "-24..-22"`, `peak`, `flashes`, `sub_bass` |
| Outros formatos | `export {out, format: prores\|webm\|gif\|png\|lottie}` (png: `out` é uma pasta) |
| Terço inferior | `lower_third {name, title, over?}` (projeto novo do modelo do motor, na cor da marca) |
| Abertura com logo | `logo_reveal {name, logo?, over?}`; a marca fica em `brand {colors, font, logo}` |
| Efeitos e comandos | os recursos `ravenrs-effects://efeitos` e `ravenrs-effects://comandos` trazem todos, com os parâmetros |

## Armadilhas
- Arquivos só dentro da pasta de trabalho (`agent_folders`): fora dela o motor recusa. Não tente outro caminho.
- `renderQueue.add` sem saída precisa do projeto salvo; use `export`, que salva e renderiza.
- Scripts (`run_script`) são recusados nesta sessão confinada.
- Um efeito novo vai para o fim da pilha: o caminho dele é o que `add_effect` devolve, não adivinhe o `#n`.
- Camada de texto muda de nome com o texto até ser renomeada (`layer.rename`).
