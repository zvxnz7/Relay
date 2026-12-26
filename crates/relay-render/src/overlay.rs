use crate::{CursorView, Viewport};
use relay_media::{CursorShape, CursorShapeKind, Rect, Size};

/// Clip a source-space cursor to the visible video and map it to the client.
pub(crate) fn cursor_rects(view: CursorView<'_>, viewport: Viewport) -> Option<(Rect, Rect)> {
    let c = view.cursor;
    let shape = c.shape.as_ref()?;
    if !c.visible || view.space.width == 0 || view.space.height == 0 {
        return None;
    }
    let sw = i64::from(view.space.width);
    let sh = i64::from(view.space.height);
    let fw = i64::from(viewport.frame.width);
    let fh = i64::from(viewport.frame.height);
    let s = viewport.source;
    let d = viewport.destination;
    // Work in source-space pixels, rounding the crop inward.
    let left = i64::from(c.x)
        .max((i64::from(s.x) * sw + fw - 1) / fw)
        .max(0);
    let top = i64::from(c.y)
        .max((i64::from(s.y) * sh + fh - 1) / fh)
        .max(0);
    let right = (i64::from(c.x) + i64::from(shape.size.width))
        .min((i64::from(s.x) + i64::from(s.width)) * sw / fw)
        .min(sw);
    let bottom = (i64::from(c.y) + i64::from(shape.size.height))
        .min((i64::from(s.y) + i64::from(s.height)) * sh / fh)
        .min(sh);
    if right <= left || bottom <= top {
        return None;
    }
    let x = |p: i64| {
        i64::from(d.x)
            + ((p * fw - i64::from(s.x) * sw) * i64::from(d.width) / (i64::from(s.width) * sw))
    };
    let y = |p: i64| {
        i64::from(d.y)
            + ((p * fh - i64::from(s.y) * sh) * i64::from(d.height) / (i64::from(s.height) * sh))
    };
    let (dx, dy, dr, db) = (x(left), y(top), x(right), y(bottom));
    if dr <= dx || db <= dy {
        return None;
    }
    Some((
        Rect {
            x: (left - i64::from(c.x)) as i32,
            y: (top - i64::from(c.y)) as i32,
            width: (right - left) as u32,
            height: (bottom - top) as u32,
        },
        Rect {
            x: dx as i32,
            y: dy as i32,
            width: (dr - dx) as u32,
            height: (db - dy) as u32,
        },
    ))
}

/// Convert DXGI cursor shapes into a small BGRA overlay. XOR pixels use a
/// visible white approximation when the underlying video is GPU-only.
pub(crate) fn cursor_pixels(shape: &CursorShape) -> Option<Vec<u8>> {
    if shape.size.width > 1024 || shape.size.height > 1024 {
        return None;
    }
    let mut pixels = vec![0; shape.size.bgra_len().ok()?];
    for y in 0..shape.size.height as usize {
        for x in 0..shape.size.width as usize {
            let dst = (y * shape.size.width as usize + x) * 4;
            match shape.kind {
                CursorShapeKind::Color | CursorShapeKind::MaskedColor => {
                    let src = y.checked_mul(shape.pitch)?.checked_add(x * 4)?;
                    let p = shape.bytes.get(src..src + 4)?;
                    if shape.kind == CursorShapeKind::Color {
                        pixels[dst..dst + 4].copy_from_slice(p);
                    } else if p[3] == 0 {
                        pixels[dst..dst + 3].copy_from_slice(&p[..3]);
                        pixels[dst + 3] = 255;
                    } else if p[..3].iter().any(|&v| v != 0) {
                        pixels[dst..dst + 4].fill(255);
                    }
                }
                CursorShapeKind::Monochrome => {
                    let src = y.checked_mul(shape.pitch)?.checked_add(x / 8)?;
                    let xor =
                        src.checked_add((shape.size.height as usize).checked_mul(shape.pitch)?)?;
                    let bit = 0x80 >> (x % 8);
                    let and = shape.bytes.get(src)? & bit != 0;
                    let xor = shape.bytes.get(xor)? & bit != 0;
                    if !and || xor {
                        let c = if xor { 255 } else { 0 };
                        pixels[dst..dst + 4].copy_from_slice(&[c, c, c, 255]);
                    }
                }
            }
        }
    }
    Some(pixels)
}

fn glyph(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 18, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        ':' => [0, 12, 12, 0, 12, 12, 0],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '/' => [1, 2, 2, 4, 8, 8, 16],
        _ => [0; 7],
    }
}

/// A small opaque bitmap for the optional performance display.
pub(crate) fn text_pixels(text: &str) -> (Size, Vec<u8>) {
    let chars: Vec<_> = text.chars().take(80).collect();
    let size = Size {
        width: (chars.len() as u32 * 12 + 8).max(8),
        height: 22,
    };
    let mut pixels = vec![0; size.bgra_len().expect("bounded overlay")];
    for p in pixels.as_chunks_mut::<4>().0.iter_mut() {
        p.copy_from_slice(&[24, 24, 24, 255]);
    }
    for (i, c) in chars.into_iter().enumerate() {
        for (y, row) in glyph(c).into_iter().enumerate() {
            for x in 0..5 {
                if row & (1 << (4 - x)) == 0 {
                    continue;
                }
                for dy in 0..2 {
                    for dx in 0..2 {
                        let offset =
                            ((4 + y * 2 + dy) * size.width as usize + 4 + i * 12 + x * 2 + dx) * 4;
                        pixels[offset..offset + 4].copy_from_slice(&[120, 255, 170, 255]);
                    }
                }
            }
        }
    }
    (size, pixels)
}
