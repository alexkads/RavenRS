//! Film Dust: dust specks and hairs caught on the film, put over the layer as a projector's dirty
//! gate shows them. Dust & Scratches takes them away; this adds them. The dirt lies in layer space,
//! so it moves with the layer (a slide's own dirt); on an adjustment layer it stays on the screen.

use std::f64::consts::TAU;

use crate::keyframe::Value;
use rayon::prelude::*;

use crate::effects::noise::spec;
use crate::effects::util::hash1;
use crate::effects::{Buf, EffectCtx, EffectSpec, num, p, pct, popup, slider};

/// Points along a hair.
const HAIR_STEPS: usize = 16;
/// The random stream of the hairs starts here, apart from the specks'.
const HAIR_STREAM: u32 = 1 << 20;

pub fn specs() -> Vec<EffectSpec> {
    vec![spec(
        "ec.noise.filmdust",
        "Film Dust",
        vec![
            p("dust", "Dust Amount", num(30.0), slider(0.0, 2000.0, 0.0, 200.0, 0)),
            p("hairs", "Hairs", num(2.0), slider(0.0, 200.0, 0.0, 20.0, 0)),
            p("size", "Size", num(4.0), slider(0.1, 200.0, 0.5, 20.0, 1)),
            p("color", "Dirt Color", Value::Enum(0), popup(&["Dark", "Light"])),
            p("opacity", "Opacity", num(80.0), pct()),
            p("holdFrames", "Hold Frames", num(1.0), slider(0.0, 1000.0, 0.0, 24.0, 0)),
            p("randomSeed", "Random Seed", num(0.0), slider(0.0, 100000.0, 0.0, 1000.0, 0)),
        ],
        film_dust,
    )]
}

fn film_dust(ctx: &EffectCtx, mut b: Buf) -> Buf {
    let count = |id: &str| ctx.params.f(id).clamp(0.0, 1e5).round() as u32;
    let (specks, hairs) = (count("dust"), count("hairs"));
    let opacity = (ctx.params.f("opacity") / 100.0).clamp(0.0, 1.0) as f32;
    let (w, h) = (b.img.width as usize, b.img.height as usize);
    if (specks == 0 && hairs == 0) || opacity <= 0.0 || w == 0 || h == 0 {
        return b;
    }
    let size = ctx.params.f("size").clamp(0.1, 1e4);
    // Hold Frames 0 keeps one pattern for the whole layer; otherwise a new one every that many frames.
    let hold = ctx.params.f("holdFrames").round();
    let frame = if hold < 1.0 { 0 } else { (ctx.time * ctx.fps() / hold).floor().clamp(0.0, f64::from(u32::MAX)) as u32 };
    let seed = ctx.seed ^ (ctx.params.f("randomSeed").clamp(0.0, 1e9) as u32).wrapping_mul(0x9E37_79B9);
    let r = |i: u32, k: u32| f64::from(hash1(i.wrapping_mul(16).wrapping_add(k), frame, seed));
    let [lw, lh] = ctx.layer_size;
    let to_buf = |x: f64, y: f64| [x * b.scale + b.offset[0], y * b.scale + b.offset[1]];
    let mut cover = vec![0f32; w * h];
    for i in 0..specks {
        let c = to_buf(r(i, 0) * lw, r(i, 1) * lh);
        // Mostly fine specks, now and then a big one.
        let radius = (size * (0.2 + 0.8 * r(i, 2).powi(3)) * b.scale).max(0.4);
        speck(&mut cover, (w, h), c, radius, (0.5 + 0.5 * r(i, 3)) as f32, r(i, 4) * TAU);
    }
    for i in 0..hairs {
        let j = HAIR_STREAM.wrapping_add(i);
        let (mut x, mut y) = (r(j, 0) * lw, r(j, 1) * lh);
        let step = size * (6.0 + 20.0 * r(j, 2)) / HAIR_STEPS as f64;
        let (mut angle, bend) = (r(j, 3) * TAU, (r(j, 4) - 0.5) * 3.0 / HAIR_STEPS as f64);
        let mut points = vec![to_buf(x, y)];
        for _ in 0..HAIR_STEPS {
            angle += bend;
            x += step * angle.cos();
            y += step * angle.sin();
            points.push(to_buf(x, y));
        }
        let half = (size * 0.08 * b.scale).max(0.3);
        hair(&mut cover, (w, h), &points, half, (0.6 + 0.4 * r(j, 5)) as f32);
    }
    let dark = ctx.params.e("color") == 0;
    b.img.data.par_iter_mut().zip(cover.par_iter()).for_each(|(px, &c)| {
        let k = c.min(1.0) * opacity;
        if k <= 0.0 {
            return;
        }
        // Premultiplied: dark dirt scales the colour down; light dirt lifts it towards the alpha.
        for ch in 0..3 {
            px[ch] = if dark { px[ch] * (1.0 - k) } else { px[ch] + (px[3] - px[ch]).max(0.0) * k };
        }
    });
    b
}

/// An irregular round speck centred on `c` (buffer pixels), anti-aliased into `cover`.
fn speck(cover: &mut [f32], (w, h): (usize, usize), c: [f64; 2], radius: f64, strength: f32, phase: f64) {
    let reach = radius * 1.4 + 1.0;
    let Some((x0, x1, y0, y1)) = clip(c, reach, w, h) else { return };
    for y in y0..y1 {
        for x in x0..x1 {
            let (dx, dy) = (x as f64 + 0.5 - c[0], y as f64 + 0.5 - c[1]);
            let theta = dy.atan2(dx);
            let edge = radius * (1.0 + 0.22 * (3.0 * theta + phase).sin() + 0.12 * (5.0 * theta - 2.0 * phase).sin());
            let v = ((edge - dx.hypot(dy) + 0.5).clamp(0.0, 1.0) as f32) * strength;
            let i = y * w + x;
            cover[i] = cover[i].max(v);
        }
    }
}

/// A hair along `points` (buffer pixels), `half` pixels either side of it, anti-aliased into `cover`.
fn hair(cover: &mut [f32], (w, h): (usize, usize), points: &[[f64; 2]], half: f64, strength: f32) {
    for seg in points.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        let reach = (b[0] - a[0]).hypot(b[1] - a[1]) * 0.5 + half + 1.0;
        let Some((x0, x1, y0, y1)) = clip(mid, reach, w, h) else { continue };
        let (vx, vy) = (b[0] - a[0], b[1] - a[1]);
        let len2 = (vx * vx + vy * vy).max(1e-12);
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f64 + 0.5 - a[0], y as f64 + 0.5 - a[1]);
                let t = ((px * vx + py * vy) / len2).clamp(0.0, 1.0);
                let d = (px - t * vx).hypot(py - t * vy);
                let v = ((half + 0.5 - d).clamp(0.0, 1.0) as f32) * strength;
                let i = y * w + x;
                cover[i] = cover[i].max(v);
            }
        }
    }
}

/// The pixels within `reach` of `c` that lie in a `w`×`h` buffer, or `None`.
fn clip(c: [f64; 2], reach: f64, w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    let lo = |v: f64| (v - reach).floor().max(0.0);
    let hi = |v: f64, n: usize| (v + reach).ceil().min(n as f64);
    let (x0, x1, y0, y1) = (lo(c[0]), hi(c[0], w), lo(c[1]), hi(c[1], h));
    (x0.is_finite() && y0.is_finite() && x1 > x0 && y1 > y0).then_some((x0 as usize, x1 as usize, y0 as usize, y1 as usize))
}

#[cfg(test)]
mod tests {
    use crate::raster::Image;

    use crate::effects::{EffectEnv, num, run_fx};
    use crate::keyframe::Value;

    fn grey() -> Image {
        Image::filled(160, 120, [0.5, 0.5, 0.5, 1.0])
    }

    fn dirt(vals: &[(&str, Value)], time: f64) -> Vec<[f32; 4]> {
        run_fx("ec.noise.filmdust", vals, grey(), time, EffectEnv::default()).img.data
    }

    #[test]
    fn dark_dirt_only_darkens_and_light_dirt_only_lightens() {
        let dark = dirt(&[("hairs", num(4.0))], 0.0);
        assert!(dark.iter().all(|p| p[0] <= 0.5 && p[3] == 1.0));
        assert!(dark.iter().filter(|p| p[0] < 0.45).count() > 30, "specks and hairs show");
        let light = dirt(&[("color", Value::Enum(1))], 0.0);
        assert!(light.iter().all(|p| p[0] >= 0.5) && light.iter().any(|p| p[0] > 0.55));
        let none = dirt(&[("dust", num(0.0)), ("hairs", num(0.0))], 0.0);
        assert!(none.iter().all(|p| p[0] == 0.5));
    }

    #[test]
    fn the_dirt_changes_each_held_span_and_stays_with_hold_zero() {
        // 30 fps by default: frames 0 and 1.
        let (a, b) = (dirt(&[], 0.0), dirt(&[], 1.0 / 30.0));
        assert_ne!(a, b);
        assert_eq!(a, dirt(&[], 0.0), "the same frame draws the same dirt");
        let held = [("holdFrames", num(0.0))];
        assert_eq!(dirt(&held, 0.0), dirt(&held, 3.0));
        let two = [("holdFrames", num(2.0))];
        assert_eq!(dirt(&two, 0.0), dirt(&two, 1.0 / 30.0));
    }
}
