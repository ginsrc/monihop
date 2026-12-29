//! MoniHop's application mark. Generated at build time without an image SDK.

// Include the common shell sizes as well as the 30 DIP launcher mark at
// 100%, 125%, 150% and 200%. Each is sampled from the design directly.
const SIZES: &[usize] = &[16, 20, 24, 26, 30, 32, 36, 38, 40, 45, 48, 60, 64, 96, 256];

type Color = [f32; 3];

fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0., 1.);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let (dx, dy) = (x.abs() - w + r, y.abs() - h + r);
    let (a, b) = (dx.max(0.), dy.max(0.));
    (a * a + b * b).sqrt() + dx.max(dy).min(0.) - r
}

// The corner facing the other screen opens onto the diagonal hop.
fn screen(x: f32, y: f32) -> f32 {
    if x > 18.5 && y < 45.5 {
        let a = (x - 18.5).powi(2) + (y - 25.).powi(2);
        let b = (x - 38.).powi(2) + (y - 45.5).powi(2);
        a.min(b).sqrt()
    } else {
        rounded(x - 23.5, y - 38.5, 14.5, 13.5, 5.5).abs()
    }
}
fn arrow(x: f32, y: f32) -> f32 {
    let t = ((x - y) * 0.5 + 32.).clamp(21., 42.);
    let shaft = (x - t).powi(2) + (y + t - 64.).powi(2);
    let horizontal = (x - x.clamp(33., 42.)).powi(2) + (y - 22.).powi(2);
    let vertical = (y - y.clamp(22., 31.)).powi(2) + (x - 42.).powi(2);
    shaft.min(horizontal.min(vertical)).sqrt()
}

/// Signed-distance coverage over the pixel footprint. The transparent
/// silhouette stays smooth on either a light or dark Windows desktop.
pub(crate) fn render(size: usize) -> Vec<[u8; 4]> {
    let pixel = 64. / size as f32;
    let compact = ((28. - size as f32) / 12.).clamp(0., 1.);
    // Strengthen strokes and remove the arrow's gradient on the smallest
    // sizes so a one-pixel transition does not swallow the white arrow.
    let radius = 2.95 + 0.55 * compact;
    let coverage = |distance: f32| (0.5 - distance / pixel).clamp(0., 1.);
    let mut pixels = Vec::with_capacity(size * size);
    for iy in 0..size {
        for ix in 0..size {
            let x = (ix as f32 + 0.5) * pixel;
            let y = (iy as f32 + 0.5) * pixel;
            let outline = rounded(x - 32., y - 32., 32., 32., 16.);
            let alpha = coverage(outline);
            let light = (x * 0.35 + y * 0.65) / 64.;
            let base = mix([22., 141., 255.], [33., 88., 238.], light * 1.95);
            let mut color = mix(base, [69., 33., 203.], (light - 0.46) * 1.94);
            color = mix(color, [115., 214., 255.], (1. - x / 45. - y / 31.) * 0.38);
            color = mix(color, [151., 208., 255.], coverage(-outline - 0.8) * 0.28);
            let from = coverage(screen(x, y) - radius);
            let to = coverage(screen(64. - x, 64. - y).min(arrow(x, y)) - radius);
            let aqua = mix([80., 229., 255.], [142., 248., 255.], x / 48.);
            color = mix(color, aqua, from);
            let beam = mix(
                [106., 240., 255.],
                [255.; 3],
                (x - y + 19.) / 20. + 1.45 * compact,
            );
            color = mix(color, beam, to);
            let [r, g, b] = color.map(|v| v.round() as u8);
            pixels.push([r, g, b, (alpha * 255.).round() as u8]);
        }
    }
    pixels
}

/// RGBA to an ICO directory with 32-bit bottom-up DIBs and 1-bit AND
/// masks. Windows RC consumes the bytes without external converter tools.
pub fn ico() -> Vec<u8> {
    let mut bytes = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
    bytes.resize(6 + 16 * SIZES.len(), 0);
    for (i, &size) in SIZES.iter().enumerate() {
        let p = render(size);
        let row = size.div_ceil(32) * 4;
        let length = 40 + size * (size * 4 + row);
        let offset = bytes.len();
        let entry = &mut bytes[6 + i * 16..][..16];
        // A zero in the one-byte width/height fields represents 256.
        entry[0] = size as u8;
        entry[1] = size as u8;
        entry[4] = 1;
        entry[6] = 32;
        entry[8..12].copy_from_slice(&(length as u32).to_le_bytes());
        entry[12..16].copy_from_slice(&(offset as u32).to_le_bytes());
        for value in [
            40,
            size,
            2 * size,
            (32 << 16) | 1,
            0,
            size * size * 4,
            0,
            0,
            0,
            0,
        ] {
            bytes.extend_from_slice(&(value as u32).to_le_bytes());
        }
        for line in p.chunks_exact(size).rev() {
            for &[r, g, b, a] in line {
                bytes.extend_from_slice(&[b, g, r, a]);
            }
        }
        for line in p.chunks_exact(size).rev() {
            let at = bytes.len();
            bytes.resize(at + row, 0);
            for (x, [_, _, _, a]) in line.iter().enumerate() {
                if *a == 0 {
                    bytes[at + x / 8] |= 128 >> (x % 8)
                }
            }
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u32_at(b: &[u8], n: usize) -> usize {
        u32::from_le_bytes(b[n..n + 4].try_into().unwrap()) as usize
    }

    #[test]
    fn icon_dir_addresses_each_complete_color_and_mask_pair() {
        let bytes = ico();
        assert_eq!(u32_at(&bytes, 0), 65536);
        assert_eq!(bytes[4] as usize, SIZES.len());
        let mut next = 6 + 16 * SIZES.len();
        for (i, &size) in SIZES.iter().enumerate() {
            let header = 6 + 16 * i;
            assert_eq!(bytes[header], size as u8);
            assert_eq!(bytes[header + 1], size as u8);
            assert_eq!(u32_at(&bytes, header + 12), next);
            assert_eq!(u32_at(&bytes, next), 40);
            assert_eq!(u32_at(&bytes, next + 4), size);
            assert_eq!(u32_at(&bytes, next + 8), 2 * size);
            assert_eq!(u32_at(&bytes, next + 12), 32 * 65536 + 1);
            let len = 40 + size * (4 * size + 4 * size.div_ceil(32));
            assert_eq!(u32_at(&bytes, header + 8), len);
            assert_eq!(bytes[next + 40 + 3], 0);
            assert_eq!(bytes[next + 40 + size * size * 4] & 128, 128);
            next += len;
        }
        assert_eq!(bytes.len(), next);
    }
    #[test]
    fn shell_scales_have_transparent_edges_and_legible_strokes() {
        for size in [16, 20, 24, 32, 48, 64, 256] {
            assert!(SIZES.contains(&size));
            let p = render(size);
            assert_eq!(p.len(), size * size);
            assert!(p.iter().any(|v| v[3] > 0 && v[3] < 255));
            assert!(
                p.iter()
                    .filter(|v| v[0] > 225 && v[1] > 225 && v[2] > 225 && v[3] == 255)
                    .count()
                    > size * size / 12
            );
            assert!(
                p.iter()
                    .filter(|v| v[0] < 160 && v[1] > 200 && v[2] > 235 && v[3] == 255)
                    .count()
                    > size * size / 32
            );
        }
    }
}
