//! The picture of sound that Smart Turn reads: Whisper's log-mel spectrum of the last eight seconds.

use super::turn::TAIL;
use std::f64::consts::PI;

/// The samples in one frame, and between one frame and the next.
const FRAME: usize = 400;
const HOP: usize = 160;
/// The tones in one frame, 40 Hz apart.
const TONES: usize = FRAME / 2 + 1;
/// The bands the tones are gathered into, and the frames in eight seconds.
pub(super) const BANDS: usize = 80;
pub(super) const FRAMES: usize = TAIL / HOP;

/// The tables the spectrum needs, worked out once.
pub(super) struct Spectrum {
    fade: Vec<f32>,
    /// For each sample of a frame, its share of each tone.
    cos: Vec<f32>,
    sin: Vec<f32>,
    /// For each band, its first tone and the weight of each tone from there.
    bands: Vec<(usize, Vec<f32>)>,
}

impl Spectrum {
    pub(super) fn new() -> Self {
        let turn = |f: fn(f64) -> f64| {
            let share = move |i: usize, tone: usize| f(2.0 * PI * (tone * i % FRAME) as f64 / FRAME as f64) as f32;
            (0..FRAME).flat_map(|i| (0..TONES).map(move |tone| share(i, tone))).collect()
        };
        // Slaney's mel scale: even steps up to 1000 Hz, then even ratios up to 8000 Hz.
        let step = 6.4f64.ln() / 27.0;
        let hz = |mel: f64| if mel < 15.0 { mel * 200.0 / 3.0 } else { 1000.0 * ((mel - 15.0) * step).exp() };
        let top = 15.0 + 8f64.ln() / step;
        let edge = |i: usize| hz(top * i as f64 / (BANDS + 1) as f64);
        let band = |b: usize| {
            let (low, middle, high) = (edge(b), edge(b + 1), edge(b + 2));
            let weight = |tone: usize| {
                let at = tone as f64 * 40.0;
                ((at - low) / (middle - low)).min((high - at) / (high - middle)).max(0.0) * 2.0 / (high - low)
            };
            let first = (0..TONES).find(|t| weight(*t) > 0.0).unwrap_or(0);
            (first, (first..TONES).map(weight).take_while(|w| *w > 0.0).map(|w| w as f32).collect())
        };
        Self {
            fade: (0..FRAME).map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / FRAME as f64).cos()) as f32).collect(),
            cos: turn(f64::cos),
            sin: turn(f64::sin),
            bands: (0..BANDS).map(band).collect(),
        }
    }

    /// The spectrum of the last eight seconds of `pcm`, silence before it when it is shorter: a row of `FRAMES` for each
    /// band.
    pub(super) fn of(&self, pcm: &[f32]) -> Vec<f32> {
        let sound = levelled(&pcm[pcm.len().saturating_sub(TAIL)..]);
        // The first frame is centred on the first sample, so sound past either end is its mirror image.
        let at = |i: isize| {
            let i = i.unsigned_abs();
            sound[if i < TAIL { i } else { 2 * (TAIL - 1) - i }]
        };
        let mut out = vec![0f32; BANDS * FRAMES];
        for frame in 0..FRAMES {
            let (mut re, mut im) = ([0f32; TONES], [0f32; TONES]);
            for i in 0..FRAME {
                let v = at((frame * HOP + i) as isize - (FRAME / 2) as isize) * self.fade[i];
                let share = i * TONES..(i + 1) * TONES;
                for ((re, im), (cos, sin)) in re.iter_mut().zip(&mut im).zip(self.cos[share.clone()].iter().zip(&self.sin[share])) {
                    *re += v * cos;
                    *im += v * sin;
                }
            }
            for (band, (first, weights)) in self.bands.iter().enumerate() {
                let power = |(i, w): (usize, &f32)| w * (re[first + i] * re[first + i] + im[first + i] * im[first + i]);
                out[band * FRAMES + frame] = weights.iter().enumerate().map(power).sum::<f32>().max(1e-10).log10();
            }
        }
        let loudest = out.iter().copied().fold(f32::MIN, f32::max);
        for v in &mut out {
            *v = (v.max(loudest - 8.0) + 4.0) / 4.0;
        }
        out
    }
}

/// `pcm` with silence before it to fill eight seconds, moved to an average of nothing and an even loudness.
fn levelled(pcm: &[f32]) -> Vec<f32> {
    let mut sound = vec![0f32; TAIL - pcm.len()];
    sound.extend_from_slice(pcm);
    let mean = sound.iter().sum::<f32>() / TAIL as f32;
    let spread = (sound.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / TAIL as f32 + 1e-7).sqrt();
    for v in &mut sound {
        *v = (*v - mean) / spread;
    }
    sound
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lights_its_own_band_while_it_sounds() {
        let tone: Vec<f32> = (0..16_000).map(|i| (2.0 * PI * 1000.0 * i as f64 / 16_000.0).sin() as f32 * 0.3).collect();
        let picture = Spectrum::new().of(&tone);
        let at = |band: usize, frame: usize| picture[band * FRAMES + frame];
        let brightest = |frame: usize| (0..BANDS).max_by(|a, b| at(*a, frame).total_cmp(&at(*b, frame))).unwrap();
        // 1000 Hz is 15 mels of the 45.2 that 81 steps cover: the 27th edge, the middle of band 26.
        assert_eq!(brightest(FRAMES - 50), 26);
        assert!(at(26, FRAMES - 50) > at(26, 100) + 1.0, "the silence before it is dark");
    }

    #[test]
    fn a_long_turn_is_read_from_its_last_eight_seconds() {
        let end: Vec<f32> = (0..TAIL).map(|i| (i as f32 * 0.3).sin() * 0.2).collect();
        let long = [vec![0.9; 50_000], end.clone()].concat();
        let spectrum = Spectrum::new();
        assert_eq!(spectrum.of(&long), spectrum.of(&end));
        assert_eq!(spectrum.of(&[]).len(), BANDS * FRAMES);
    }
}
