use super::{EffectSpec, hash1};
pub(crate) use crate::effects::{pct, pt};

pub(crate) fn spec(id: &'static str, name: &'static str, params: Vec<crate::effects::ParamSpec>, render: crate::effects::RenderFn) -> EffectSpec {
    EffectSpec { id, name, category: "Simulation", params, render, gpu: false, float: true }
}

/// Deterministic hash → [0, 1).
#[inline]
pub(crate) fn h(i: u32, k: u32, seed: u32) -> f32 {
    hash1(i, k, seed)
}

/// Signed hash → [-1, 1).
#[inline]
pub(crate) fn hs(i: u32, k: u32, seed: u32) -> f32 {
    hash1(i, k, seed) * 2.0 - 1.0
}
