# ravenrs-effects

Headless motion-graphics engine for [RavenRS](https://github.com/alexkads/RavenRS): what an
After Effects-class compositor does, with no window. Compositions; text, shape, solid and footage
layers; 3D cameras and lights; keyframes with easing; more than 300 effects; expressions and
scripts; a render queue to H.264, ProRes, HEVC, AV1, VP9, GIF and image sequences; Lottie, SVG,
PDF, PSD and AEP; timeline interchange (FCP XML, OTIO, EDL); and the MCP server an agent drives
it through, confined to the folders it is given.

```rust
use ravenrs_effects::{automation, host};
use serde_json::json;

// A session with no window, driven as an agent drives it.
let mut server = automation::McpServer::new(automation::Backend::headless(host::headless_session()));
let call = |server: &mut automation::McpServer, name: &str, args: serde_json::Value| {
    let msg = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } });
    server.handle(&msg).unwrap()
};
call(&mut server, "command_run", json!({ "id": "comp.new", "params": { "name": "Olá", "width": 320, "height": 180, "duration": 1.0 } }));
let frame = call(&mut server, "render_frame", json!({ "time": 0.5, "max_side": 160 }));
assert_eq!(frame["result"]["isError"], json!(false));
```

`tools/ravenrs-effects-video-cli` runs it in its own process to make videos from a prompt and
the vintage slide projector gallery.

The engine comes from [EffectCraft](https://github.com/storytold/effectcraft), as the fork
[alexkads/effectcraft](https://github.com/alexkads/effectcraft) carries it, with the
[craft-libs](https://github.com/storytold/craft-libs), [FilmCraft](https://github.com/storytold/filmcraft)
and [VectorCraft](https://github.com/storytold/vectorcraft) crates it uses copied in as modules by
`scripts/storytold/convert.py`; see `NOTICE` and `.claude/skills/ravenrs-effectcraft`. Its window
is not here. The CPU renderer is the reference; the GPU compositor (`gpu::Gpu`, on wgpu: Metal,
Vulkan, Direct3D 12) comes along on the native targets and renders when a session attaches it
(`session.accel = Some(Arc::new(Gpu::try_headless()?))`), as `effectcraft-cli --gpu` does.

EffectCraft's own tests come along and pass: 5,399 in `cargo nextest run --manifest-path
camadas/ia-video/Cargo.toml -p ravenrs-effects`, with the 7 its authors mark `#[ignore]`
(speed measurements, the `.aep` version corpus and a mapped Windows drive) skipped.

Licensed under MIT or Apache-2.0, except the `sam2` module (Apache-2.0); see `NOTICE`.
