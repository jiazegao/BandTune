//! The cover as the player shows it: 130 x 130 pixels with round corners, in the
//! firmware's own picture format, and a color that suits it.

pub const SIDE: usize = 130;
const CORNER: f64 = 22.0;
/// Size of the finished file.
pub const FILE: usize = 12 + 4 * SIDE * SIDE;

/// Red, green, blue and opacity of every pixel, row by row.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

pub struct Cover {
    /// The file for the band.
    pub file: Vec<u8>,
    /// The cover's main color, dark enough for white text: 0xRRGGBB.
    pub tint: u32,
}

impl Cover {
    /// Takes the middle square of the picture. None if there is nothing in it.
    pub fn new(picture: &Picture) -> Option<Self> {
        let Picture {
            width,
            height,
            ref rgba,
        } = *picture;
        if width == 0 || height == 0 || rgba.len() != 4 * width * height {
            return None;
        }
        let square = shrink(rgba, width, height);
        let mut file = Vec::with_capacity(FILE);
        let side = (SIDE as u16).to_le_bytes();
        file.extend([0x19, 0x10, 0, 0]);
        file.extend(side);
        file.extend(side);
        file.extend((4 * SIDE as u16).to_le_bytes());
        file.extend([0, 0]);
        for (at, [red, green, blue]) in square.iter().enumerate() {
            file.extend([*blue, *green, *red, corner(at % SIDE, at / SIDE)]);
        }
        Some(Self {
            file,
            tint: tint(&square),
        })
    }
}

/// Every new pixel is the average of the area it covers. What is see-through becomes dark.
fn shrink(rgba: &[u8], width: usize, height: usize) -> Vec<[u8; 3]> {
    let side = width.min(height);
    let (left, top) = ((width - side) / 2, (height - side) / 2);
    let step = side as f32 / SIDE as f32;
    // For each new row or column: which old ones lie in it, and with what share.
    let shares: Vec<Vec<(usize, f32)>> = (0..SIDE)
        .map(|new| {
            let (from, to) = (new as f32 * step, (new + 1) as f32 * step);
            (from as usize..(to.ceil() as usize).min(side).max(from as usize + 1))
                .map(|old| (old, to.min((old + 1) as f32) - from.max(old as f32)))
                .filter(|(_, share)| *share > 0.0)
                .collect()
        })
        .collect();
    let mut out = Vec::with_capacity(SIDE * SIDE);
    for rows in &shares {
        for columns in &shares {
            let (mut sum, mut all) = ([0.0f32; 3], 0.0);
            for (y, down) in rows {
                for (x, across) in columns {
                    let at = 4 * ((top + y) * width + left + x);
                    let share = down * across;
                    let opacity = f32::from(rgba[at + 3]) / 255.0;
                    for (sum, value) in sum.iter_mut().zip(&rgba[at..at + 3]) {
                        let value = f32::from(*value) * opacity + 28.0 * (1.0 - opacity);
                        *sum += value * share;
                    }
                    all += share;
                }
            }
            out.push(sum.map(|sum| (sum / all).round().clamp(0.0, 255.0) as u8));
        }
    }
    out
}

/// How much of a pixel is inside of the round corners, tested at 8 x 8 points.
fn corner(x: usize, y: usize) -> u8 {
    let far = |x: f64, y: f64| {
        let from_center = |at: f64| (at - SIDE as f64 / 2.0).abs() - (SIDE as f64 / 2.0 - CORNER);
        let (dx, dy) = (from_center(x), from_center(y));
        dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - CORNER
    };
    let points = || (0..8).map(|step| (f64::from(step) + 0.5) / 8.0);
    let inside = points()
        .flat_map(|dy| points().map(move |dx| (dx, dy)))
        .filter(|(dx, dy)| far(x as f64 + dx, y as f64 + dy) < 0.0)
        .count();
    (inside as f64 / 64.0 * 255.0).round_ties_even() as u8
}

/// As the eye sees it: 0 is black, 1 is white.
fn brightness(rgb: [f64; 3]) -> f64 {
    let part = |value: f64| match value {
        value if value > 10.0 => ((value / 255.0 + 0.055) / 1.055).powf(2.4),
        value => value / 3294.6,
    };
    0.2126 * part(rgb[0]) + 0.7152 * part(rgb[1]) + 0.0722 * part(rgb[2])
}

/// The main color, dark enough for white text (at least 10 to 1 in contrast). A gray
/// cover gives a gray.
fn tint(square: &[[u8; 3]]) -> u32 {
    let mut hues = [[0.0f64; 4]; 24];
    let mut mean = [0.0f64; 3];
    let mut count = 0.0;
    for rgb in square.iter().step_by(3) {
        count += 1.0;
        let [red, green, blue] = rgb.map(f64::from);
        for (mean, value) in mean.iter_mut().zip([red, green, blue]) {
            *mean += value;
        }
        let high = red.max(green).max(blue);
        let span = high - red.min(green).min(blue);
        if span < 24.0 {
            continue;
        }
        let hue = if high == red {
            (green - blue) / span
        } else if high == green {
            2.0 + (blue - red) / span
        } else {
            4.0 + (red - green) / span
        };
        let weight = span * high / 255.0;
        let hue = &mut hues[(hue.rem_euclid(6.0) * 4.0) as usize % 24];
        for (sum, value) in hue.iter_mut().zip([red, green, blue, 1.0]) {
            *sum += value * weight;
        }
    }
    let near = |at: usize| {
        let mut sum = [0.0; 4];
        for by in [23, 0, 1] {
            sum.iter_mut()
                .zip(hues[(at + by) % 24])
                .for_each(|(sum, value)| *sum += value);
        }
        sum
    };
    // The first of the strongest, should two be equal.
    let best = (0..24).map(near).fold(
        [0.0; 4],
        |best, hue| if hue[3] > best[3] { hue } else { best },
    );
    let color = if best[3] > 6.0 * count {
        [best[0] / best[3], best[1] / best[3], best[2] / best[3]]
    } else {
        mean.map(|sum| sum / count)
    };
    let highest = color.iter().fold(1.0f64, |high, value| high.max(*value));
    let mut scale = (120.0 / highest).min(1.0);
    while brightness(color.map(|value| value * scale)) > 0.05 {
        scale *= 0.97;
    }
    let [red, green, blue] = color.map(|value| ((value * scale) as u32).max(16));
    red << 16 | green << 8 | blue
}
