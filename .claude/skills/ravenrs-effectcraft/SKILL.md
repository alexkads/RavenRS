---
name: ravenrs-effectcraft
description: Como o ravenrs-effects (motor de motion graphics sem tela - composições, camadas, keyframes, 300+ efeitos, expressões, scripts, fila de render para H.264/ProRes/HEVC/AV1/GIF/Lottie e o servidor MCP) veio do EffectCraft (fork alexkads/effectcraft), junto com os crates do craft-libs (em quatro revisões), do FilmCraft, do VectorCraft e do craft-ai-integrations que ele usa, e como trazer uma revisão nova sem perder o que é nosso - conversão com scripts/storytold, mescla em três vias, licenças, mudanças locais e testes. Use sempre que for atualizar, sincronizar ou corrigir o ravenrs-effects, comparar com o EffectCraft ou o effectcraft-cli, mexer em src/craft, src/film, src/vector ou src/third_party dele, ou no motor embutido do tools/ravenrs-effects-video-cli, mesmo que o pedido só diga "puxar as novidades do EffectCraft" ou "vídeo por IA".
---

# ravenrs-effects e o EffectCraft

O `crates/ravenrs-effects` é uma cópia convertida do motor sem tela do **EffectCraft** como o
fork **alexkads/effectcraft** o carrega (https://github.com/alexkads/effectcraft, fork de
https://github.com/storytold/effectcraft, MIT OR Apache-2.0) e dos crates que ele usa por git:
craft-libs, FilmCraft, VectorCraft e craft-ai-integrations. Os commits de origem estão no
`NOTICE`. Os nomes e logos ArtCraft, EffectCraft, FilmCraft e VectorCraft são marcas: aparecem só
no `NOTICE`, no README, nesta skill e como crédito, nunca em API pública, ícones ou telas.

Converta do **fork**, não do storytold: o CLI depende do que só o fork tem (alexkads/effectcraft#1,
scripts dentro das raízes e o efeito Film Dust; alexkads/effectcraft#2, os quatro testes que o #1
deixou falhando).

## O que veio e o que ficou

| origem | módulo nosso | o que é |
|---|---|---|
| EffectCraft `crates/{time,geom,color,raster,path,keyframe,text,model}` | mesmos nomes | tempo, geometria, cor, buffers, caminhos, keyframes, texto, modelos 3D |
| `crates/project`, `crates/effects` | `project`, `effects` | o projeto (composições, camadas, footage) e o catálogo de efeitos |
| `crates/{track,segment,sam2}` | mesmos nomes | rastreio, recorte e o SAM2 (Apache-2.0 só; pesos baixados, nunca embutidos) |
| `crates/render`, `crates/media`, `crates/export` | mesmos nomes | render na CPU, leitura de footage, fila de render |
| `crates/{lottie,svg,pdf,psd,aep,interchange}` | mesmos nomes | os outros formatos |
| `crates/{expr,script,plugin,helper-host}` | `expr`, `script`, `plugin`, `helper_host` | expressões e scripts (boa), plug-ins em sandbox (wasmi) |
| `crates/engine`, `crates/host` | `engine`, `host` | os 768 comandos com desfazer; a sessão montada |
| `crates/automation` | `automation` | o servidor MCP (`McpServer`, `Backend::headless`, `Confinement`) |
| craft-libs (46 crates, em `8fa4db64`, `33be3562`, `241ed386`) | `craft::<nome>` | codecs, contêineres, formatos, CMS, PDF, JSON-RPC… |
| craft-libs `vendor/hayro-syntax` (`8fa4db64`) | `third_party::hayro_syntax` | o parser de PDF remendado |
| craft-libs `vendor/linesweeper` (`98583a57`) | `third_party::linesweeper` | booleanas de caminhos, remendado |
| FilmCraft (13 crates, `e7345f6e`) | `film::<nome>` | decodificação de footage e timelines |
| VectorCraft `crates/{geom,pathops}` (`6b3a6b87`) | `vector::geom`, `vector::pathops` | geometria por trás do `craft::svg` |
| craft-ai-integrations `crates/app/ai-agents` (`d94a3593`) | `craft::ai_agents` | as configurações de agentes do `craft::control` |

Ficou de fora: o `ui-egui` (a tela deles), os apps, o `xtask`. O `gpu` (o compositor wgpu, #1388)
entrou como módulo `gpu`, só fora do wasm32 (o `wgpu` já era dependência nativa); o
`windows-registry` dele vem só no Windows. Do `craft-automation` vêm só `args.rs` e
`security.rs`, e do `craft-platform` só `clock.rs` e `owner_only.rs` (`"only"` no perfil, com o
`mod.rs` nosso): o resto deles é da janela e puxaria `craft-theme`, `craft-host`, `craft-i18n`,
`craft-tracked` e o proc-macro `craft-ui-macros`, que não cabe como módulo.

`craft-exr` e `craft-xml` aparecem em duas revisões no EffectCraft: aqui ficam uma vez só, o
`craft-exr` na `241ed386` (a que o EffectCraft nomeia) e o `craft-xml` na `8fa4db64` (a mais nova).

Os craft-libs, o FilmCraft, o VectorCraft e os vendorizados entram sem testes
(`"tests": false, "unit_tests": false`). As features desligadas viram `cfg(any())`: o código fica
no repositório, compilado fora. As ligadas são as que o `cargo tree -e normal` do
`effectcraft-cli mcp --headless` liga (pacotes `engine`, `automation`, `host`, `export`, `render`).

## Como a conversão funciona

```bash
S=<scratchpad>
scripts/storytold/convert.py effectcraft ~/Projects/effectcraft <commit do fork> $S/saida \
    --with craft-libs=$S/craft-libs --with filmcraft=$S/filmcraft \
    --with vectorcraft=$S/vectorcraft@<commit> --with craft-ai-integrations=$S/craft-ai-integrations@<commit>
```

O craft-libs e o FilmCraft não levam revisão no `--with`: cada fonte tem `rev_from`, a linha do
`Cargo.toml` raiz do EffectCraft (naquele commit) cujo `rev =` ela usa (`craft-mime` → `8fa4db64`,
`craft-timeline` → `33be3562`, `craft-exr` → `241ed386`, `linesweeper` → `98583a57`,
`filmcraft-codecs` → `e7345f6e`). O VectorCraft e o craft-ai-integrations são fixados pelo
`Cargo.toml` do craft-libs, não do EffectCraft: o commit vai no `--with` (está no `NOTICE`).
Com clones parciais (`--filter=blob:none`) a conversão leva ~7 min.

Regras gerais do conversor estão no topo de `scripts/storytold/convert.py`; as que este perfil
trouxe valem para todos e têm teste em `scripts/storytold/convert_test.py`: `rev_from`;
`extern crate self as <nome>;` removido; `#![recursion_limit]` tratado como coisa da raiz;
`#[path]` para arquivo de outra fonte reescrito; `env!("CARGO_PKG_VERSION")` trocado pela versão
do crate de origem (o `Cargo.toml` dele, ou o do workspace dele, na revisão lida): no nosso daria
27.x, e o codificador H.264 grava `craft-h264enc <versão>` no MP4, então os bytes fixados mudavam
e o motor se apresentava como "EffectCraft 27.1.28"; caminhos lidos em tempo de execução
(`format!("{}/…", env!("CARGO_MANIFEST_DIR"))`, `Path::new(env!(…)).join("…")`) apontados para onde
caem, com a pasta inteira copiada quando o teste a lista; `"--exact", "<caminho>"` de um teste que
roda o próprio binário prefixado com o módulo; `test` depois de outro predicado num `cfg`
(`any(feature = "x", test)`) desligado junto com os testes, nunca no atributo que um `cfg_attr`
aplica; `#[cfg(any())] mod x;` sem o arquivo (módulo de teste de uma fonte sem testes) removido,
porque o rustfmt o abre mesmo desligado; `"readme": true` traz o README mesmo com `tests: false`;
e `replace_first`, as trocas feitas antes de tudo. As próprias do perfil, em
`projects.json`:

- `replace` no `film::codecs` (`symphonia` → `symphonia_05`: o FilmCraft usa a 0.5, o resto a 0.6),
  no `craft::ps` (`skrifa` → `skrifa_047` e `miniz_oxide` → `miniz_oxide_08`), no `film::media`
  (o alias `craft_tiff_ycbcr`, a mesma revisão do `craft-tiff`, some) e no
  `third_party::hayro_syntax` (o `allow(unsafe_code)` do único transmute, como no `ravenrs-pdf`, e
  o tipo `&[u8]` escrito onde outro crate do build implementa `AsRef` para `[u8]`).
- `craft::psd`: `testgen` e `test-support` ligados, porque os testes do `psd` do EffectCraft leem
  o corpus gerado.
- `readme: true` em `craft::codepage`, `craft::xml` e `craft::zip`: o código deles inclui o README
  como documentação (`ReadmeExamples`), e os exemplos rodam como doctests.
- `replace_first` no `host`: o teste de relink lia o ícone do app EffectCraft (uma marca); aqui ele
  desenha um PNG qualquer, e o ícone não é copiado.
- `replace` no `engine`: o teste das páginas de ajuda acha o caminho do arquivo depois de `/assets/`.
- `replace` com "one initializer" em `automation`, `craft::doc`, `film::codecs`, `film::media`,
  `media` e `pdf` (testes): `let mut x = T::default(); x.campo = …` vira `T { campo: …,
  ..Default::default() }`. Na origem `T` era de outro crate (e o clippy não pedia); aqui é nosso, e o
  `field_reassign_with_default` pede. No `film::codecs` também `Box::new(Decoder::new())` →
  `Box::default()` (`box_default`).
- `replace` no `engine` (`system/logging.rs`): a versão entra no texto do `writeln!`, não como
  argumento literal (`write_literal`, que a regra da versão de origem provocava).

## O que é nosso

Rodar o conversor nos commits do `NOTICE` reproduz `src/`, `tests/` e `assets/`, exceto:

- `src/lib.rs`: a raiz, com a documentação, o exemplo, `VERSION` e `UPSTREAM_VERSION`,
  `recursion_limit = "256"` (o do `script`), `extern crate alloc` (os `no_std`), `extern crate self
  as ravenrs_effects` (os ajudantes de teste do `aep` usados também pelos testes do `engine`),
  `allow(unreachable_patterns)` (o `_` dos `match` sobre enums `#[non_exhaustive]` de outra fonte),
  `allow(dead_code)` em `craft` e os `allow` de lints do `third_party`, e os quatro `allow(rustdoc::…)`
  dos comentários das fontes, com links que só resolviam no crate de origem (#1432).
- `src/craft/automation/mod.rs` e `src/craft/platform/mod.rs` (as fontes com `"only"`).
- no `lib.rs`, `automation` e `craft::automation` só fora do wasm32, como no EffectCraft (só os
  apps nativos montam o servidor MCP);
- no `lib.rs`, `gpu` só fora do wasm32 (o `wgpu` é dependência só dos alvos nativos); no
  `Cargo.toml`, o `windows-registry` dele (`=0.6.1`, como lá) só no Windows;
- `Cargo.toml` com `candle-core`/`candle-nn` 0.11 no lugar do `=0.9.2` do EffectCraft: o 0.9.2 traz
  o `zip 7` (RUSTSEC-2026-0367) e o `ravenrs-ai` já usa o 0.11; os testes do `sam2` passam, mas os de
  referência contra o PyTorch só rodam com os pesos `sam2.1-hiera-tiny` (`EFFECTCRAFT_SAM2_DIR`);
- `Cargo.toml` (as versões deles; `unsafe_code = "deny"`, não `forbid`, por causa do hayro) e, em
  `camadas/ia-video/Cargo.toml`, `[profile.dev.package.ravenrs-effects] opt-level = 3`: o
  EffectCraft compila `effects`, `render` e `raster` assim, e os hashes dourados de partículas e
  simulação e os bytes fixados do H.264 só batem nesse nível (o compilador dobra contas de ponto
  flutuante na compilação);
  `NOTICE`, `README.md`, `LICENSES/` e `rustfmt.toml` (o do EffectCraft);
- `src/effects/catalog.rs`, `src/render/pipeline.rs` (`run_effect_stack`) e os testes em
  `src/gpu/tests/{fx_generate,adjust}.rs`: o preset do Add Grain roda na GPU, e um efeito com ajuste
  só da CPU corta a sequência em vez de tirar a pilha inteira da GPU (#1434);
- `tests/media_it/footage.rs`, `reference_frame_in`: o quadro de referência que o ffmpeg extrai pede o
  croma centrado (`in_h_chr_pos=128:in_v_chr_pos=128`), como o motor converte. O ffmpeg 9.1 passou a
  seguir a posição gravada no arquivo, e o MXF ficava em 35,00 dB, no limite do teste (#1391).

Toda mudança nossa dentro de `src/` e `tests/` leva um comentário `RavenRS:`. Ao acrescentar uma,
liste-a aqui.

## O motor embutido no CLI

`tools/ravenrs-effects-video-cli/src/engine.rs`: `Engine::Embedded` (padrão) roda
`automation::McpServer::serve` numa thread com 64 MiB de pilha, falando as mesmas linhas JSON-RPC
por um `std::io::pipe`, com andamento e cancelamento iguais aos do processo filho. A sessão é a do
`effectcraft-cli mcp --headless --empty`: `host::headless_session()`, `Confinement` na pasta de
trabalho (mais a pasta dos auto-saves com `--autosave`), scripts só com `--allow-scripts`.
`Engine::Program` roda um `effectcraft-cli`: só com `--window` (a janela é o app EffectCraft) ou
quando `RAVENRS_EFFECTCRAFT_CLI` aponta um (para comparar).

Com `Start { gpu: true }` (`--gpu`, `mcp --gpu`) a sessão embutida recebe o compositor de GPU
(`gpu::Gpu::try_headless()`, como o `effectcraft-cli --gpu`), embrulhado no `Counted` de
`src/gpu.rs`, que repassa cada método do `Accelerator` e conta os quadros que a GPU fez
(`Session::gpu().frames()`); sem adaptador, fica na CPU com o motivo em `accel_note`. Método novo no
trait `Accelerator` precisa ser repassado ali, senão cai no padrão do trait e vai para a CPU.

## Trazer uma revisão nova

```bash
S=<scratchpad>
for r in craft-libs filmcraft vectorcraft craft-ai-integrations; do
  git clone --filter=blob:none https://github.com/storytold/$r.git $S/$r
done
git -C ~/Projects/effectcraft fetch && git -C ~/Projects/effectcraft log --oneline -1 origin/main
OLD=$(grep -o '[0-9a-f]\{40\}' crates/ravenrs-effects/NOTICE | sed -n 1p)
NEW=$(git -C ~/Projects/effectcraft rev-parse origin/main)
VC=$(grep -o '[0-9a-f]\{40\}' crates/ravenrs-effects/NOTICE | sed -n 7p)   # VectorCraft
AI=$(grep -o '[0-9a-f]\{40\}' crates/ravenrs-effects/NOTICE | sed -n 8p)   # craft-ai-integrations
# Uma função, não uma variável com os --with: o zsh não divide "$W" em palavras.
converte() { scripts/storytold/convert.py effectcraft ~/Projects/effectcraft "$1" "$2" \
  --with craft-libs=$S/craft-libs --with filmcraft=$S/filmcraft \
  --with vectorcraft=$S/vectorcraft@$VC --with craft-ai-integrations=$S/craft-ai-integrations@$AI; }
converte $OLD $S/old
converte $NEW $S/new
diff -r $S/old/src crates/ravenrs-effects/src   # só os arquivos da seção acima
scripts/storytold/merge.py effectcraft $S/old $S/new
```

Confira a ordem dos commits no `NOTICE` antes de usar os `sed -n`.

1. O `diff` antes da mescla confere a conversão: algo fora de "O que é nosso" quer dizer que o
   conversor ou a lista estão desatualizados.
2. Dependências novas: `git -C ~/Projects/effectcraft diff $OLD $NEW -- Cargo.toml 'crates/*/Cargo.toml'`.
   Um crate novo (`craft-*`, `filmcraft-*`) vira fonte no `projects.json` (módulo, nunca
   dependência git), com `rev_from` e as features que o `cargo tree -e normal` do conjunto acima
   liga. Uma versão de dependência externa que passe a existir em duas majors vira alias
   (`nome_XY = { package = … }`) e `replace` na fonte que usa a velha.
3. Atualize os commits no `NOTICE` e as licenças se veio material de terceiros novo (o `NOTICE` e o
   `ATTRIBUTION.md` de cada repositório dizem).

## Testar

```bash
# na worktree da tarefa, com nice -n 10, -j 4 e CARGO_INCREMENTAL=0
cargo nextest run --manifest-path camadas/ia-video/Cargo.toml -p ravenrs-effects
cargo test --manifest-path camadas/ia-video/Cargo.toml -p ravenrs-effects --doc
cargo clippy --manifest-path camadas/ia-video/Cargo.toml -p ravenrs-effects --all-targets -- -D warnings
cargo tree --manifest-path camadas/ia-video/Cargo.toml -p ravenrs-effects | grep -c 'git+'   # tem de dar 0
cargo nextest run --manifest-path tools/ravenrs-effects-video-cli/Cargo.toml
cargo deny check
cargo xtask pr
python3 scripts/storytold/convert_test.py
```

Os testes de origem do EffectCraft rodam todos convertidos: 5.399 passando no nextest, com 7
pulados pelo `#[ignore]` que já tinham lá, sem nenhum `#[ignore]` nosso:

| Teste | Motivo (o deles) |
|---|---|
| `engine::output_guard::…::a_real_mapped_drive_is_its_unc_path` | precisa de um drive de rede mapeado (Windows) |
| `aep_it import::versions::copies_saved_as_25x_and_24x_import_like_the_2026_file` | precisa do corpus de versões do `.aep` |
| `export_it vp9_roundtrip::bench_720p` | medição de velocidade do codificador |
| `export_it av1_encoder::bench::bench_lavfi`, `bench_intra`, `bench_1080p_loop`, `bench_rate_control` | medições de velocidade do AV1 | Quando um falhar depois de uma conversão, rode o mesmo teste no fork antes de mexer aqui: se
falhar lá também, a correção vai num PR para alexkads/effectcraft (foi assim no #2) e a conversão
parte do commit dele.

Os testes do CLI comparam o motor embutido com o `effectcraft-cli` do fork quando ele existe
(`~/Projects/effectcraft/target/release`): os mesmos comandos e a mesma galeria do projetor.
