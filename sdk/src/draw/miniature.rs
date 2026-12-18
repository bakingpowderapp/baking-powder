use super::{Fill, Lens, PERCENT, Rect, Theme, Tone};
use std::sync::LazyLock;

const FULL: usize = PERCENT as usize;
const WHOLE: u32 = (FULL * FULL) as u32;
const BAND_UNITS: usize = 1 << 21;
const LEVELS: usize = 1 << u8::BITS;
const OPAQUE: u32 = 0xFF00_0000;
const GREY: u32 = 0x0001_0101;
const BARE: Fill = Fill { rect: Rect::new(0, 0, 0, 0), tone: Tone::Ground, toward: Tone::Ground, mix: 0, slim: false };

static LIGHT: LazyLock<[u16; LEVELS]> = LazyLock::new(|| std::array::from_fn(|level| (linear(level as f64 / f64::from(u8::MAX)) * f64::from(u16::MAX)).round() as u16));
static LEVEL: LazyLock<Vec<u8>> = LazyLock::new(|| (0..=u16::MAX).map(|light| (encoded(f64::from(light) / f64::from(u16::MAX)) * f64::from(u8::MAX)).round() as u8).collect());

fn linear(level: f64) -> f64 {
    if level <= 0.040_45 { level / 12.92 } else { ((level + 0.055) / 1.055).powf(2.4) }
}

fn encoded(light: f64) -> f64 {
    if light <= 0.003_130_8 { light * 12.92 } else { 1.055 * light.powf(2.4_f64.recip()) - 0.055 }
}

fn level(theme: Theme, fill: Fill) -> usize {
    (theme.rgba(fill)[0].clamp(0.0, 1.0) * f64::from(u8::MAX)).round() as usize
}

pub struct Picture<'a> {
    pub pixels: &'a [u32],
    pub width: usize,
    pub height: usize,
}

pub enum Frame<'a> {
    Fills(&'a [Fill]),
    Picture(Picture<'a>),
}

struct Span {
    left: u32,
    right: u32,
    top: u32,
    bottom: u32,
    light: u16,
}

#[derive(Default)]
pub struct Miniature {
    width: usize,
    step: usize,
    stride: usize,
    taps: Vec<(u32, u32)>,
    spans: Vec<Span>,
    band: Vec<u16>,
    sums: Vec<u32>,
    pixels: Vec<u32>,
}

impl Miniature {
    pub fn frame<'a>(&'a mut self, fills: &'a [Fill], theme: Theme, lens: Lens, width: i32, height: i32) -> Frame<'a> {
        if !lens.unit_under_pixel() {
            *self = Miniature::default();
            return Frame::Fills(fills);
        }
        let step = (i64::from(lens.percent) * i64::from(lens.pixels)).max(1) as usize;
        Frame::Picture(self.paint(fills, theme, step, width.max(0) as usize, height.max(0) as usize))
    }

    fn paint(&mut self, fills: &[Fill], theme: Theme, step: usize, width: usize, height: usize) -> Picture<'_> {
        if width == 0 || height == 0 {
            return Picture { pixels: &[], width: 0, height: 0 };
        }
        if (width, step) != (self.width, self.step) {
            self.reshape(width, step);
        }
        let (across, down, rows) = ((width * step).div_ceil(FULL), (height * step).div_ceil(FULL), (BAND_UNITS / width).clamp(1, height));
        self.lay(fills, theme, width, height);
        self.band.resize(rows * width, 0);
        self.sums.resize(width, 0);
        self.pixels.resize(across * down, 0);
        let covered = self.spans.first().is_some_and(|span| (span.left, span.top, span.right as usize, span.bottom as usize) == (0, 0, width, height));
        let ground = LIGHT[level(theme, BARE)];
        let mut lines = self.pixels.chunks_exact_mut(across);
        let (mut filled, mut held) = (0, 0);
        for top in (0..height).step_by(rows) {
            held = rows.min(height - top);
            let (first, last) = (top as u32, (top + held) as u32);
            let band = &mut self.band[..held * width];
            if !covered {
                band.fill(ground);
            }
            for span in self.spans.iter().filter(|span| span.top < last && span.bottom > first) {
                let (from, to) = ((span.top.max(first) - first) as usize, (span.bottom.min(last) - first) as usize);
                for row in band.chunks_exact_mut(width).take(to).skip(from) {
                    row[span.left as usize..span.right as usize].fill(span.light);
                }
            }
            for line in band.chunks_exact(width) {
                let weight = step.min(FULL - filled);
                gather(&mut self.sums, line, weight, filled == 0);
                filled += weight;
                if filled == FULL {
                    if let Some(pixels) = lines.next() {
                        emit(pixels, &self.sums, &self.taps, self.stride);
                    }
                    filled = step - weight;
                    if filled > 0 {
                        gather(&mut self.sums, line, filled, true);
                    }
                }
            }
        }
        if filled > 0 {
            gather(&mut self.sums, &self.band[(held - 1) * width..held * width], FULL - filled, false);
            if let Some(pixels) = lines.next() {
                emit(pixels, &self.sums, &self.taps, self.stride);
            }
        }
        Picture { pixels: &self.pixels, width: across, height: down }
    }

    fn reshape(&mut self, width: usize, step: usize) {
        let columns = (width * step).div_ceil(FULL);
        let units = |column: usize| column * FULL / step..(column * FULL + FULL).div_ceil(step);
        let stride = (0..columns).map(|column| units(column).len()).max().unwrap_or(1);
        self.taps.clear();
        self.taps.resize(columns * stride, (0, 0));
        for (column, taps) in self.taps.chunks_exact_mut(stride).enumerate() {
            let (start, end) = (column * FULL, column * FULL + FULL);
            for (tap, unit) in taps.iter_mut().zip(units(column)) {
                *tap = (unit.min(width - 1) as u32, (end.min(unit * step + step) - start.max(unit * step)) as u32);
            }
        }
        (self.width, self.step, self.stride) = (width, step, stride);
    }

    fn lay(&mut self, fills: &[Fill], theme: Theme, width: usize, height: usize) {
        let light: &[u16; LEVELS] = &LIGHT;
        let clamp = |at: i64, limit: usize| at.clamp(0, limit as i64) as u32;
        self.spans.clear();
        self.spans.extend(fills.iter().filter_map(|&fill| {
            let Rect { x, y, w, h } = fill.rect;
            let (x, y) = (i64::from(x), i64::from(y));
            let span = Span { left: clamp(x, width), right: clamp(fill.right(x, x + i64::from(w)), width), top: clamp(y, height), bottom: clamp(y + i64::from(h), height), light: light[level(theme, fill)] };
            (span.left < span.right && span.top < span.bottom).then_some(span)
        }));
    }
}

fn gather(sums: &mut [u32], line: &[u16], weight: usize, fresh: bool) {
    let weight = weight as u32;
    if fresh {
        sums.iter_mut().zip(line).for_each(|(sum, &light)| *sum = weight * u32::from(light));
    } else {
        sums.iter_mut().zip(line).for_each(|(sum, &light)| *sum += weight * u32::from(light));
    }
}

fn emit(pixels: &mut [u32], sums: &[u32], taps: &[(u32, u32)], stride: usize) {
    let level: &[u8] = &LEVEL;
    for (pixel, taps) in pixels.iter_mut().zip(taps.chunks_exact(stride)) {
        let sum: u32 = taps.iter().map(|&(unit, weight)| weight * sums[unit as usize]).sum();
        *pixel = OPAQUE | (GREY * u32::from(level[((sum + WHOLE / 2) / WHOLE) as usize]));
    }
}
