//! The tray icon bitmap, drawn in code: the Deni AI mark (white) on an indigo
//! rounded square, rasterized from the mark's SVG path data
//! (deni-ai-new `apps/web/src/components/deni-ai-icon.tsx`) with 4×4
//! supersampling. The mark's curves are degenerate (control points on the
//! line), so treating every segment end point as a polygon vertex is exact
//! enough at tray sizes, and no image files or decoders are needed.

/// The three filled shapes of the mark in a 512×512 view box.
const MARK_PATHS: [&str; 3] = [
    "M129.74,237.23 C129.74,263.33 129.74,288.96 129.74,314.82 C175.3,314.82 220.53,314.82 265.96,314.82 C265.96,279.7 265.96,244.76 265.96,209.37 C227.44,209.37 188.87,209.37 150.11,209.37 C143.19,193.3 136.4,177.54 129.35,161.15 C131.82,161.15 133.43,161.15 135.04,161.15 C189.03,161.21 243.02,161.27 297.01,161.33 C309.7,161.34 314.16,165.77 314.16,178.41 C314.17,229.07 314.13,279.72 314.24,330.38 C314.25,333.83 313.27,336.22 310.78,338.61 C303.32,345.75 296.2,353.24 288.76,360.41 C287.38,361.73 285.14,362.89 283.29,362.9 C216.81,363.02 150.32,363 83.84,362.99 C83.36,362.99 82.88,362.88 82.13,362.78 C82.13,319.68 82.13,276.62 82.13,233 C91,233 99.94,233 108.88,233 C114.71,233 120.55,233.17 126.37,232.93 C129.49,232.8 130.07,234.2 129.74,237.23 z",
    "M419.76,316 C419.76,331.79 419.76,347.07 419.76,362.68 C403.78,362.68 388.08,362.68 372.11,362.68 C372.11,319.66 372.11,276.64 372.11,233.3 C387.74,233.3 403.46,233.3 419.76,233.3 C419.76,260.7 419.76,288.1 419.76,316 z",
    "M371.85,188 C371.85,178.89 371.85,170.28 371.85,161.44 C387.87,161.44 403.45,161.44 419.4,161.44 C419.4,177.1 419.4,192.8 419.4,208.81 C403.75,208.81 388.05,208.81 371.85,208.81 C371.85,202.03 371.85,195.27 371.85,188 z",
];

/// Aizome `primary` in light mode, oklch(0.42 0.15 272).
const BACKGROUND: [u8; 3] = [0x33, 0x41, 0x9d];

/// Vertices of a path: the end point of every `M`/`L`/`C` segment.
fn polygon(path: &str) -> Vec<(f32, f32)> {
    let mut points = Vec::new();
    for segment in path.split(['M', 'L', 'C', 'z', 'Z']) {
        let numbers: Vec<f32> = segment
            .split([' ', ','])
            .filter_map(|token| token.trim().parse().ok())
            .collect();
        if numbers.len() >= 2 {
            let n = numbers.len();
            points.push((numbers[n - 2], numbers[n - 1]));
        }
    }
    points
}

/// Even-odd point-in-polygon test.
fn inside(polygons: &[Vec<(f32, f32)>], x: f32, y: f32) -> bool {
    let mut hit = false;
    for polygon in polygons {
        let mut j = polygon.len() - 1;
        for i in 0..polygon.len() {
            let (xi, yi) = polygon[i];
            let (xj, yj) = polygon[j];
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                hit = !hit;
            }
            j = i;
        }
    }
    hit
}

/// RGBA pixels of a `size`×`size` icon.
pub fn rgba(size: u32) -> Vec<u8> {
    const SAMPLES: u32 = 4;
    let polygons: Vec<_> = MARK_PATHS.iter().map(|path| polygon(path)).collect();
    let size_f = size as f32;
    let radius = size_f * 0.22;
    // The mark spans roughly x 82..420, y 161..363 of 512; scale it to ~80%
    // of the icon width and center it.
    let (min_x, max_x, min_y, max_y) = (82.0, 420.0, 161.0, 363.0);
    let scale = (size_f * 0.80) / (max_x - min_x);
    let offset_x = (size_f - (max_x - min_x) * scale) / 2.0;
    let offset_y = (size_f - (max_y - min_y) * scale) / 2.0;

    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let (mut shape, mut mark) = (0u32, 0u32);
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = px as f32 + (sx as f32 + 0.5) / SAMPLES as f32;
                    let y = py as f32 + (sy as f32 + 0.5) / SAMPLES as f32;
                    if in_rounded_square(x, y, size_f, radius) {
                        shape += 1;
                        let mx = (x - offset_x) / scale + min_x;
                        let my = (y - offset_y) / scale + min_y;
                        if inside(&polygons, mx, my) {
                            mark += 1;
                        }
                    }
                }
            }
            let total = (SAMPLES * SAMPLES) as f32;
            let coverage = shape as f32 / total;
            let white = if shape == 0 {
                0.0
            } else {
                mark as f32 / shape as f32
            };
            let blend = |base: u8| (base as f32 + (255.0 - base as f32) * white).round() as u8;
            out.extend_from_slice(&[
                blend(BACKGROUND[0]),
                blend(BACKGROUND[1]),
                blend(BACKGROUND[2]),
                (coverage * 255.0).round() as u8,
            ]);
        }
    }
    out
}

fn in_rounded_square(x: f32, y: f32, size: f32, radius: f32) -> bool {
    let cx = x.clamp(radius, size - radius);
    let cy = y.clamp(radius, size - radius);
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= radius * radius
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_parse_into_polygons() {
        let polygons: Vec<_> = MARK_PATHS.iter().map(|path| polygon(path)).collect();
        assert!(polygons.iter().all(|polygon| polygon.len() >= 5));
        // The dot of the "i" and the stem are inside, the gap between is not.
        assert!(inside(&polygons, 395.0, 185.0));
        assert!(inside(&polygons, 395.0, 300.0));
        assert!(!inside(&polygons, 395.0, 220.0));
    }

    #[test]
    fn icon_has_transparent_corners_and_a_white_mark() {
        let size = 32;
        let pixels = rgba(size);
        assert_eq!(pixels.len(), (size * size * 4) as usize);
        assert_eq!(pixels[3], 0, "top-left corner is transparent");
        let center = ((size / 2) * size + size / 2) as usize * 4;
        assert_eq!(pixels[center + 3], 255, "center is opaque");
        let whites = pixels
            .chunks(4)
            .filter(|p| p[0] > 230 && p[1] > 230 && p[2] > 230 && p[3] == 255)
            .count();
        assert!(whites > 40, "the mark is drawn ({whites} white pixels)");
    }
}
