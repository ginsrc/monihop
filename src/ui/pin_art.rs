//! A pin uses the full hit area as its icon, with no window-colour backing.
use super::icon_art;

/// Fill the top-down 32bpp DIB. Overlays change RGB within the icon, never
/// its silhouette. Windows expects premultiplied BGRA for ULW_ALPHA.
pub fn raster(dst: &mut [u32], side: usize, loan: bool, edge: Option<u8>) {
    let scale = 36.0 / side as f32;
    for (i, (out, [mut r, mut g, mut b, a])) in
        dst.iter_mut().zip(icon_art::render(side)).enumerate()
    {
        if loan || edge.is_some() {
            let x = ((i % side) as f32 + 0.5) * scale;
            let y = ((i / side) as f32 + 0.5) * scale;
            let mut overlay = |distance: f32, color: [u8; 3]| {
                let opacity = (0.5 - distance / scale).clamp(0., 1.);
                let mix = |from: u8, to: u8| {
                    (f32::from(from) * (1. - opacity) + f32::from(to) * opacity).round() as u8
                };
                r = mix(r, color[0]);
                g = mix(g, color[1]);
                b = mix(b, color[2]);
            };
            if let Some(which) = edge {
                let (along, depth) = match which {
                    0 => (x, y),
                    1 => (y, 36. - x),
                    2 => (x, 36. - y),
                    _ => (y, x),
                };
                overlay(
                    (along - along.clamp(12., 24.)).hypot(depth - 1.6) - 1.25,
                    [18, 223, 245],
                );
            }
            if loan {
                let radius = (x - 28.25).hypot(y - 28.25);
                overlay(radius - 5.1, [36, 57, 176]);
                overlay(radius - 4.0, [255, 209, 126]);
            }
        }
        let mul = |v: u8| ((u16::from(v) * u16::from(a) + 127) / 255) as u8;
        *out = u32::from_le_bytes([mul(b), mul(g), mul(r), a]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_launcher_has_no_light_matte_at_any_dpi() {
        for side in [36usize, 45, 54, 63, 72, 90, 108] {
            let rgba = icon_art::render(side);
            let mut pin = vec![0u32; side * side];
            for edge in [None, Some(0), Some(1), Some(2), Some(3)] {
                for borrowed in [false, true] {
                    raster(&mut pin, side, borrowed, edge);
                    assert_eq!(pin[0], 0);
                    assert_eq!(pin[side * side - 1], 0);
                    assert!(pin.iter().any(|v| v >> 24 > 0 && v >> 24 < 255));
                    for (&pixel, &[r, g, b, a]) in pin.iter().zip(&rgba) {
                        let [pb, pg, pr, pa] = pixel.to_le_bytes();
                        assert_eq!(pa, a);
                        assert!(pr <= pa && pg <= pa && pb <= pa);
                        if !borrowed && edge.is_none() {
                            for (source, pre) in [(r, pr), (g, pg), (b, pb)] {
                                for bg in [20, 250] {
                                    let expected =
                                        (source as u32 * a as u32 + bg * (255 - a as u32) + 127)
                                            / 255;
                                    let shown = pre as u32 + (bg * (255 - a as u32) + 127) / 255;
                                    assert!(shown.abs_diff(expected) <= 1);
                                }
                            }
                        }
                    }
                    for i in [
                        side / 2,
                        side * (side / 2),
                        side * (side / 2 + 1) - 1,
                        side * (side - 1) + side / 2,
                    ] {
                        let [b, _, r, a] = pin[i].to_le_bytes();
                        assert_eq!(a, 255);
                        assert!(b > r + 50, "unexpected outer edge: {:08x}", pin[i]);
                    }
                }
            }
        }
    }
}
