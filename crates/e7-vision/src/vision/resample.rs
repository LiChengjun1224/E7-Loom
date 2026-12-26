//! 与 image 0.25 的 Triangle 对齐。只计算用到的输出行，保持整图的采样中心和运算顺序。
use image::RgbImage;
use std::ops::Range;

#[derive(Default)]
struct Axis {
    input: u32,
    spans: Vec<(usize, Range<usize>)>,
    weights: Vec<f32>,
}

impl Axis {
    fn prepare(&mut self, input: u32, output: u32) {
        if self.input == input && self.spans.len() == output as usize {
            return;
        }
        self.input = input;
        self.spans.clear();
        self.weights.clear();
        let ratio = input as f32 / output as f32;
        let radius = ratio.max(1.0);
        for i in 0..output {
            let center = (i as f32 + 0.5) * ratio;
            let left = ((center - radius).floor() as u32).min(input - 1);
            let right = ((center + radius).ceil() as u32).clamp(left + 1, input);
            let start = self.weights.len();
            let mut sum = 0.0;
            for src in left..right {
                let distance = ((src as f32 - (center - 0.5)) / radius).abs();
                let weight = (1.0 - distance).max(0.0);
                self.weights.push(weight);
                sum += weight;
            }
            for weight in &mut self.weights[start..] {
                *weight /= sum;
            }
            self.spans.push((left as usize, start..self.weights.len()));
        }
    }
}

#[derive(Default)]
pub(crate) struct Resampler {
    x: Axis,
    y: Axis,
    line: Vec<f32>,
    output: RgbImage,
}

impl Resampler {
    /// `rows` 是目标图的行号。不同位置即使裁出的高度相同，首行采样相位也可能不同。
    pub(crate) fn rows(
        &mut self,
        image: &RgbImage,
        [x, y, width, height]: [u32; 4],
        [out_width, out_height]: [u32; 2],
        rows: Range<u32>,
    ) -> &RgbImage {
        debug_assert!(
            width > 0 && height > 0 && x + width <= image.width() && y + height <= image.height()
        );
        debug_assert!(out_width > 0 && out_height > 0 && rows.end <= out_height);
        if self.output.dimensions() != (out_width, rows.len() as u32) {
            let mut bytes = std::mem::take(&mut self.output).into_raw();
            bytes.resize(out_width as usize * rows.len() * 3, 0);
            self.output = RgbImage::from_raw(out_width, rows.len() as u32, bytes).unwrap();
        }
        self.x.prepare(width, out_width);
        self.y.prepare(height, out_height);
        self.line.resize(width as usize * 3, 0.0);
        let stride = image.width() as usize * 3;
        let origin = y as usize * stride + x as usize * 3;
        let dst = self
            .output
            .as_mut()
            .chunks_exact_mut(out_width as usize * 3);
        for (out_y, row) in rows.zip(dst) {
            let (top, range) = &self.y.spans[out_y as usize];
            self.line.fill(0.0);
            for (i, &weight) in self.y.weights[range.clone()].iter().enumerate() {
                let start = origin + (top + i) * stride;
                let src = &image.as_raw()[start..start + self.line.len()];
                for (v, &channel) in self.line.iter_mut().zip(src) {
                    *v += channel as f32 * weight;
                }
            }
            for ((left, range), pixel) in self.x.spans.iter().zip(row.as_chunks_mut::<3>().0) {
                let mut rgb = [0.0; 3];
                let src = self.line[left * 3..].as_chunks::<3>().0;
                for (&weight, channels) in self.x.weights[range.clone()].iter().zip(src) {
                    for c in 0..3 {
                        rgb[c] += channels[c] * weight;
                    }
                }
                *pixel = rgb.map(|v| v.round() as u8);
            }
        }
        &self.output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::imageops::{FilterType, crop_imm, resize};

    #[test]
    fn partial_rows_match_whole_triangle_resize_byte_for_byte() {
        let mut resampler = Resampler::default();
        let mut seed = 0x7da0_5c31u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let input = RgbImage::from_fn(64, 60, |_, _| {
            image::Rgb([next() as u8, next() as u8, next() as u8])
        });
        for case in 0..10_000 {
            let (x, y) = (next() % 7, next() % 5);
            let (w, h) = (1 + next() % 37, 1 + next() % 29);
            let (dw, dh) = if case % 7 == 0 {
                (w, h)
            } else {
                (1 + next() % 23, 1 + next() % 31)
            };
            let start = next() % dh;
            let end = start + 1 + next() % (dh - start);
            let full = resize(&*crop_imm(&input, x, y, w, h), dw, dh, FilterType::Triangle);
            let expected = crop_imm(&full, 0, start, dw, end - start).to_image();
            let actual = resampler.rows(&input, [x, y, w, h], [dw, dh], start..end);
            assert_eq!(
                actual.as_raw(),
                expected.as_raw(),
                "seed=0x7da05c31 case={case} {w}x{h} -> {dw}x{dh} {start}..{end}"
            );
        }
    }
}
