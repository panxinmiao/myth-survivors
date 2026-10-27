//! Original runtime-generated telegraph masks, reconstructed from the pinned
//! AzerothSurvivors executable. See artifacts/decal-restoration/source-bindings.json.
//! These are not WoW BLP files. Keep float alpha through mip generation, as the
//! original 0x1400e3a00 iterator does, and quantize only each upload level.
use crate::presentation::wow_effect_pass::FxTexture;

const SIZES: [(u32, u32); 8] = [
    (512, 512),
    (512, 512),
    (8, 256),
    (8, 256),
    (8, 256),
    (8, 256),
    (256, 8),
    (256, 4),
];

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - (t + t))
}

fn alpha(kind: usize, u: f32, v: f32, feather: f32) -> f32 {
    let (x, y) = (u + u - 1., v + v - 1.);
    match kind {
        0 | 1 => {
            let radius = x.hypot(y);
            let edge = ((1. - radius) / feather).clamp(0., 1.);
            if kind == 1 {
                edge
            } else {
                let r = radius.min(1.);
                edge * (r * r * r * 0.22 + 0.1)
            }
        }
        2 => {
            let q = y.abs();
            q * q * q * 0.22 + 0.1
        }
        3 => 1.,
        4 => {
            let q = y.abs();
            let halo = (-3. * q).exp() * 0.5;
            let core = 1. - smooth((q - 0.06) / 0.05);
            halo.max(core) * (1. - smooth((q - 0.8) / 0.199_999_99))
        }
        5 | 6 => {
            let q = if kind == 5 { y } else { u - 1. };
            let profile = if q > 0. {
                (-7. * q).exp() * 0.45
            } else {
                (1. - smooth((-0.03 - q) / 0.04)).max((2.4 * q).exp() * 0.4)
            };
            profile * (1. - smooth((q.abs() - 0.8) / 0.199_999_99))
        }
        7 => {
            let a = (u * 43.982_3).sin() * 0.5 + 0.5;
            let b = (u * 18.849_556 + 1.3).sin() * 0.5 + 0.5;
            a * 0.55 * b + 0.45
        }
        _ => unreachable!(),
    }
    .clamp(0., 1.)
}

fn pack(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|a| [255, 255, 255, (a.clamp(0., 1.) * 255.).round() as u8])
        .collect()
}

pub(super) fn textures() -> Vec<FxTexture> {
    SIZES
        .into_iter()
        .enumerate()
        .map(|(kind, (width, height))| {
            let feather = 2. / width.min(height) as f32;
            let mut values: Vec<_> = (0..height)
                .flat_map(|y| {
                    (0..width).map(move |x| {
                        alpha(
                            kind,
                            (x as f32 + 0.5) / width as f32,
                            (y as f32 + 0.5) / height as f32,
                            feather,
                        )
                    })
                })
                .collect();
            let rgba = pack(&values);
            let mut mipmaps = Vec::new();
            let (mut w, mut h) = (width as usize, height as usize);
            while w > 1 || h > 1 {
                let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
                let mut next = Vec::with_capacity(nw * nh);
                for y in 0..nh {
                    for x in 0..nw {
                        let (x0, x1, y0, y1) = (
                            (x * 2).min(w - 1),
                            (x * 2 + 1).min(w - 1),
                            (y * 2).min(h - 1),
                            (y * 2 + 1).min(h - 1),
                        );
                        next.push(
                            ((values[y0 * w + x0] + values[y0 * w + x1])
                                + values[y1 * w + x0]
                                + values[y1 * w + x1])
                                * 0.25,
                        );
                    }
                }
                mipmaps.push(pack(&next));
                values = next;
                (w, h) = (nw, nh);
            }
            FxTexture {
                width,
                height,
                rgba,
                mipmaps,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_mask_dimensions_and_full_float_mip_chain() {
        for (texture, (width, height)) in textures().iter().zip(SIZES) {
            assert_eq!((texture.width, texture.height), (width, height));
            assert_eq!(texture.rgba.len(), (width * height * 4) as usize);
            let (mut w, mut h) = (width, height);
            for mip in &texture.mipmaps {
                w = (w / 2).max(1);
                h = (h / 2).max(1);
                assert_eq!(mip.len(), (w * h * 4) as usize);
                assert!(mip
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|p| p[..3] == [255, 255, 255]));
            }
            assert_eq!((w, h), (1, 1));
        }
    }
    #[test]
    fn source_masks_keep_round_empty_corners_and_asymmetric_progress_edge() {
        assert_eq!(alpha(0, 0., 0., 2. / 512.), 0.);
        assert!((alpha(0, 0.5, 0.5, 2. / 512.) - 0.1).abs() < 1e-6);
        assert_eq!(alpha(1, 0.5, 0.5, 2. / 512.), 1.);
        assert!(alpha(5, 0.5, 0.3, 0.25) > alpha(5, 0.5, 0.7, 0.25));
        assert!(alpha(6, 0.9, 0.5, 0.25) > alpha(6, 0.1, 0.5, 0.25));
    }
}
