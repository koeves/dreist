//! Tempo, beat and downbeat detection for the slicer, an addition to the
//! original (which takes the tempo only from a sidecar, the loop length or
//! the file name).
//!
//! - Onset envelope: log-magnitude spectral flux at 5 ms hops, full band and
//!   below 150 Hz, less its local mean.
//! - Tempo: the envelope's autocorrelation at the first four multiples of
//!   each beat period in 60..200 BPM, weighted toward 120 BPM against
//!   octave errors (fast drum and bass reads as half time).
//! - Beat phase: a comb over the envelope, then a straight-line fit through
//!   the sharpest attack near each beat (sample resolution).
//! - Downbeat: the one beat in four with the strongest low-band onsets.

use rustfft::{FftPlanner, num_complex::Complex32};

/// The tempo range searched without a hint.
pub const MIN_BPM: f64 = 60.0;
pub const MAX_BPM: f64 = 200.0;

/// A steady beat: tempo, beat period and the first downbeat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatGrid {
    pub bpm: f64,
    /// Frames per beat.
    pub period: f64,
    /// The first downbeat, in frames (0 ≤ downbeat < one bar).
    pub downbeat: f64,
    /// 0..1: how clearly the beat stands out of the envelope.
    pub confidence: f32,
}

impl BeatGrid {
    /// A grid at `bpm` with a downbeat at `downbeat`.
    pub fn new(bpm: f64, sample_rate: f32, downbeat: f64) -> BeatGrid {
        let period = 60.0 * sample_rate as f64 / bpm.max(1.0);
        BeatGrid { bpm, period, downbeat: downbeat.rem_euclid(period * 4.0), confidence: 1.0 }
    }

    /// Frames per 4/4 bar.
    pub fn bar(&self) -> f64 {
        self.period * 4.0
    }

    /// The bar line nearest to frame `f`.
    pub fn nearest_bar(&self, f: f64) -> f64 {
        let b = self.bar();
        self.downbeat + ((f - self.downbeat) / b).round() * b
    }

    /// The whole bars from the first downbeat that fit in `frames`
    /// (a bar 2 % short still counts): `(start, end, bars)`.
    pub fn bar_region(&self, frames: u32) -> Option<(u32, u32, u32)> {
        let b = self.bar();
        if b <= 0.0 || self.downbeat >= frames as f64 {
            return None;
        }
        let n = ((frames as f64 - self.downbeat) / b + 0.02).floor();
        if n < 1.0 {
            return None;
        }
        let start = self.downbeat.round() as u32;
        let end = ((self.downbeat + n * b).round() as u32).min(frames);
        Some((start, end, n as u32))
    }

    /// Frames from `start` on, every `beats` beats (fractions too), before
    /// `end`.
    pub fn divisions(&self, start: u32, end: u32, beats: f64) -> Vec<u32> {
        let step = self.period * beats;
        if step < 1.0 {
            return vec![start];
        }
        (0..).map(|k| (start as f64 + k as f64 * step).round() as u32).take_while(|&f| f < end).collect()
    }
}

/// The onset envelope: one value per `hop` frames, frame `f` centred on
/// sample `f · hop`.
struct Onsets {
    hop: usize,
    full: Vec<f32>,
    low: Vec<f32>,
}

fn onsets(mono: &[f32], sr: f32) -> Onsets {
    let hop = ((sr / 200.0).round() as usize).max(1);
    let n = ((sr / 48.0) as usize).max(64).next_power_of_two();
    let frames = mono.len() / hop + 1;
    let window: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (i as f32 * std::f32::consts::TAU / n as f32).cos()).collect();
    let fft = FftPlanner::<f32>::new().plan_fft_forward(n);
    let bins = n / 2 + 1;
    let low_bins = ((150.0 * n as f32 / sr).ceil() as usize).clamp(2, bins);
    let mut prev = vec![0.0f32; bins];
    let mut prev_low = vec![0.0f32; low_bins];
    let mut buf = vec![Complex32::new(0.0, 0.0); n];
    let (mut full, mut low) = (Vec::with_capacity(frames), Vec::with_capacity(frames));
    let scale = 1000.0 / n as f32;
    for f in 0..frames {
        let start = (f * hop) as i64 - (n / 2) as i64;
        for (i, b) in buf.iter_mut().enumerate() {
            let k = start + i as i64;
            let s = if k < 0 || k as usize >= mono.len() { 0.0 } else { mono[k as usize] };
            *b = Complex32::new(s * window[i], 0.0);
        }
        fft.process(&mut buf);
        let (mut sf, mut sl) = (0.0f32, 0.0f32);
        for k in 0..bins {
            let lin = buf[k].norm() * scale;
            let m = (1.0 + lin).ln();
            sf += (m - prev[k]).max(0.0);
            prev[k] = m;
            // The low band unsquashed: a kick's few loud bins outweigh a
            // snare's noise.
            if (1..low_bins).contains(&k) {
                sl += (lin - prev_low[k]).max(0.0);
                prev_low[k] = lin;
            }
        }
        full.push(sf);
        low.push(sl);
    }
    let half = 25;
    Onsets { hop, full: less_local_mean(&full, half), low: less_local_mean(&low, half) }
}

/// `x` less its mean over ±`half` values, clipped at 0.
fn less_local_mean(x: &[f32], half: usize) -> Vec<f32> {
    let mut sum = vec![0.0f64; x.len() + 1];
    for (i, v) in x.iter().enumerate() {
        sum[i + 1] = sum[i] + *v as f64;
    }
    (0..x.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(x.len()));
            (x[i] as f64 - (sum[b] - sum[a]) / (b - a) as f64).max(0.0) as f32
        })
        .collect()
}

/// `x` at a fractional index (linear), 0 outside.
fn at(x: &[f32], i: f64) -> f32 {
    if i < 0.0 {
        return 0.0;
    }
    let k = i.floor() as usize;
    if k + 1 >= x.len() {
        return if k < x.len() { x[k] } else { 0.0 };
    }
    let t = (i - k as f64) as f32;
    x[k] * (1.0 - t) + x[k + 1] * t
}

/// The tempo (BPM) whose period and first three multiples correlate best,
/// within `lo..=hi`; `prior` weighs toward 120.
fn tempo(o: &[f32], frames_per_min: f64, lo: f64, hi: f64, prior: bool) -> Option<f64> {
    let max_lag = ((4.0 * frames_per_min / lo).ceil() as usize + 2).min(o.len().saturating_sub(1));
    if max_lag < 4 {
        return None;
    }
    let acf: Vec<f32> = (0..=max_lag)
        .map(|l| {
            let n = o.len() - l;
            (o[..n].iter().zip(&o[l..]).map(|(a, b)| (*a * *b) as f64).sum::<f64>() / n as f64) as f32
        })
        .collect();
    if acf[0] <= 0.0 {
        return None;
    }
    let mut best: Option<(f64, f64)> = None;
    let mut bpm = lo;
    while bpm <= hi + 1e-9 {
        let lag = frames_per_min / bpm;
        let ks: Vec<f64> = (1..=4).map(|k| k as f64 * lag).filter(|l| *l <= max_lag as f64).collect();
        if !ks.is_empty() {
            let s = ks.iter().map(|l| at(&acf, *l) as f64).sum::<f64>() / ks.len() as f64;
            let w = if prior { (-0.5 * (bpm / 120.0).log2().powi(2)).exp() } else { 1.0 };
            if best.is_none_or(|b| s * w > b.1) {
                best = Some((bpm, s * w));
            }
        }
        bpm += 0.05;
    }
    best.map(|b| b.0)
}

/// The best period (frames) and phase near `bpm` (±0.6 %) by a comb over
/// the envelope, and how much the best phase stands out (0..1).
fn comb(o: &[f32], frames_per_min: f64, bpm: f64) -> (f64, f64, f32, f64) {
    let mut best = (frames_per_min / bpm, 0.0, f64::MIN, 0.0);
    let steps = 120;
    for s in 0..=steps {
        let b = bpm * (1.0 - 0.006 + 0.012 * s as f64 / steps as f64);
        let p = frames_per_min / b;
        let beats = ((o.len() as f64) / p).floor() as usize;
        if beats == 0 {
            continue;
        }
        let mut total = 0.0;
        let mut phases = 0;
        let mut top = (0.0, f64::MIN);
        let mut ph = 0.0;
        while ph < p {
            let v = (0..beats).map(|j| at(o, ph + j as f64 * p) as f64).sum::<f64>() / beats as f64;
            total += v;
            phases += 1;
            if v > top.1 {
                top = (ph, v);
            }
            ph += 0.5;
        }
        if top.1 > best.2 {
            best = (p, top.0, top.1, total / phases.max(1) as f64);
        }
    }
    let conf = if best.2 > 0.0 { (1.0 - best.3 / best.2).clamp(0.0, 1.0) as f32 } else { 0.0 };
    (best.0, best.1, conf, best.2)
}

/// Sharpest attacks: the log-energy rise of 256-frame windows every 32
/// frames, `(position, rise)` with the position at the window's newest hop.
struct Attacks {
    hop: usize,
    end: usize,
    rise: Vec<f32>,
}

fn attacks(mono: &[f32]) -> Attacks {
    let (hop, w) = (32usize, 256usize);
    let mut sum = vec![0.0f64; mono.len() + 1];
    for (i, v) in mono.iter().enumerate() {
        sum[i + 1] = sum[i] + (*v as f64) * (*v as f64);
    }
    let count = mono.len().saturating_sub(w) / hop + 1;
    let e: Vec<f64> = (0..count).map(|i| sum[(i * hop + w).min(mono.len())] - sum[i * hop]).collect();
    let eps = e.iter().sum::<f64>() / count.max(1) as f64 * 1e-3 + 1e-12;
    let rise = (0..count).map(|i| if i == 0 { 0.0 } else { ((e[i] + eps) / (e[i - 1] + eps)).ln().max(0.0) as f32 }).collect();
    Attacks { hop, end: w - hop / 2, rise }
}

impl Attacks {
    /// The sharpest attack within `radius` frames of `t`: (frame, rise).
    fn near(&self, t: f64, radius: f64) -> Option<(f64, f32)> {
        let lo = ((t - radius - self.end as f64) / self.hop as f64).ceil().max(1.0) as usize;
        let hi = (((t + radius - self.end as f64) / self.hop as f64).floor().max(0.0) as usize).min(self.rise.len().saturating_sub(1));
        (lo..=hi).filter(|&i| i < self.rise.len()).map(|i| ((i * self.hop + self.end) as f64, self.rise[i])).max_by(|a, b| a.1.total_cmp(&b.1))
    }
}

/// Least squares `y = a + b·x`.
fn fit(pts: &[(f64, f64)]) -> Option<(f64, f64)> {
    let n = pts.len() as f64;
    if pts.len() < 2 {
        return None;
    }
    let (mx, my) = (pts.iter().map(|p| p.0).sum::<f64>() / n, pts.iter().map(|p| p.1).sum::<f64>() / n);
    let sxx: f64 = pts.iter().map(|p| (p.0 - mx).powi(2)).sum();
    if sxx <= 0.0 {
        return None;
    }
    let b = pts.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>() / sxx;
    Some((my - b * mx, b))
}

/// Detect the beat of a constant-tempo recording. With `hint` (a tempo
/// from the file name, say) only tempos within 4 % of it are considered.
/// `None` for audio under 1.5 s or without a beat.
pub fn track(left: &[f32], right: Option<&[f32]>, sample_rate: f32, hint: Option<f64>) -> Option<BeatGrid> {
    let sr = sample_rate as f64;
    if sr <= 0.0 || (left.len() as f64) < 1.5 * sr {
        return None;
    }
    let mono: Vec<f32> = match right {
        Some(r) => left.iter().zip(r).map(|(a, b)| (a + b) * 0.5).collect(),
        None => left.to_vec(),
    };
    let on = onsets(&mono, sample_rate);
    let fpm = 60.0 * sr / on.hop as f64;
    let (lo, hi, prior) = match hint.filter(|h| (20.0..=1000.0).contains(h)) {
        Some(h) => (h * 0.96, h * 1.04, false),
        None => (MIN_BPM, MAX_BPM, true),
    };
    let bpm0 = tempo(&on.full, fpm, lo, hi, prior)?;
    let (p, phase, confidence, _) = comb(&on.full, fpm, bpm0);
    if confidence <= 0.0 {
        return None;
    }
    // Sample resolution: a line through the sharpest attack near each beat
    // (the stronger half), outliers over 6 ms dropped.
    let (mut a, mut b) = (phase * on.hop as f64, p * on.hop as f64);
    let att = attacks(&mono);
    let radius = (0.035 * sr).min(b * 0.25);
    let beats = ((mono.len() as f64 - a) / b).floor().max(0.0) as usize + 1;
    let hits: Vec<(f64, f64, f32)> = (0..beats).filter_map(|j| att.near(a + j as f64 * b, radius).map(|(t, r)| (j as f64, t, r))).collect();
    if hits.len() >= 4 {
        let mut rises: Vec<f32> = hits.iter().map(|h| h.2).collect();
        rises.sort_by(f32::total_cmp);
        let median = rises[rises.len() / 2];
        let mut pts: Vec<(f64, f64)> = hits.iter().filter(|h| h.2 >= median).map(|h| (h.0, h.1)).collect();
        for _ in 0..3 {
            let Some((fa, fb)) = fit(&pts) else { break };
            if (fb / b - 1.0).abs() > 0.01 {
                break;
            }
            let keep: Vec<(f64, f64)> = pts.iter().copied().filter(|(x, y)| (y - (fa + fb * x)).abs() <= 0.006 * sr).collect();
            if keep.len() < 4 || keep.len() * 4 < pts.len() {
                break;
            }
            (a, b) = (fa, fb);
            if keep.len() == pts.len() {
                break;
            }
            pts = keep;
        }
    }
    // Downbeat: the beat of four with the strongest low-band onsets.
    let strength = |t: f64| {
        let f = (t / on.hop as f64).round() as i64;
        let pick = |x: &[f32]| (f - 2..=f + 2).filter(|&k| k >= 0 && (k as usize) < x.len()).map(|k| x[k as usize]).fold(0.0f32, f32::max);
        pick(&on.low) + 0.25 * pick(&on.full)
    };
    let mut score = [0.0f64; 4];
    let mut count = [0usize; 4];
    for j in 0..beats {
        let t = a + j as f64 * b;
        if t >= 0.0 && t < mono.len() as f64 {
            score[j % 4] += strength(t) as f64;
            count[j % 4] += 1;
        }
    }
    let k = (0..4).max_by(|&x, &y| (score[x] / count[x].max(1) as f64).total_cmp(&(score[y] / count[y].max(1) as f64))).unwrap_or(0);
    // The first downbeat (one a few ms early counts as at 0).
    let mut downbeat = a + k as f64 * b;
    let early = 0.01 * sr;
    while downbeat < -early {
        downbeat += 4.0 * b;
    }
    while downbeat - 4.0 * b >= -early {
        downbeat -= 4.0 * b;
    }
    Some(BeatGrid { bpm: 60.0 * sr / b, period: b, downbeat: downbeat.max(0.0), confidence })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const SR: f32 = 44100.0;

    /// A deterministic noise source.
    struct Lcg(u32);
    impl Lcg {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
            (self.0 >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        }
    }

    /// A drum loop at `bpm` for `secs`: kick on 1 and the "and" of 3, snare
    /// on 2 and 4, closed hats on eighths; the first downbeat at `first`
    /// seconds (beats before it are played as a pickup).
    pub(crate) fn drums(bpm: f64, secs: f64, first: f64) -> Vec<f32> {
        let n = (secs * SR as f64) as usize;
        let mut v = vec![0.0f32; n];
        let beat = 60.0 / bpm;
        let mut rng = Lcg(7);
        let mut add = |t: f64, kind: u8, v: &mut Vec<f32>| {
            if t < 0.0 {
                return;
            }
            let s0 = (t * SR as f64).round() as usize;
            let len = match kind {
                0 => 0.25,
                1 => 0.15,
                _ => 0.04,
            };
            for i in 0..(len * SR as f64) as usize {
                let Some(o) = v.get_mut(s0 + i) else { break };
                let tt = i as f32 / SR;
                *o += match kind {
                    0 => (std::f32::consts::TAU * (55.0 + 80.0 * (-tt * 30.0).exp()) * tt).sin() * (-tt * 12.0).exp() * 0.9,
                    1 => rng.next() * (-tt * 25.0).exp() * 0.5 + (std::f32::consts::TAU * 190.0 * tt).sin() * (-tt * 30.0).exp() * 0.3,
                    _ => rng.next() * (-tt * 120.0).exp() * 0.15,
                };
            }
        };
        let first_bar = -((first / (4.0 * beat)).ceil());
        let mut bar = first_bar as i64;
        loop {
            let t0 = first + bar as f64 * 4.0 * beat;
            if t0 > secs {
                break;
            }
            add(t0, 0, &mut v);
            add(t0 + 2.5 * beat, 0, &mut v);
            add(t0 + beat, 1, &mut v);
            add(t0 + 3.0 * beat, 1, &mut v);
            for e in 0..8 {
                add(t0 + e as f64 * 0.5 * beat, 2, &mut v);
            }
            bar += 1;
        }
        v
    }

    fn check(bpm: f64, first: f64) {
        let v = drums(bpm, 20.0, first);
        let g = track(&v, None, SR, None).unwrap_or_else(|| panic!("no beat at {bpm}"));
        assert!((g.bpm - bpm).abs() < 0.05, "{bpm} BPM from {first}s: got {g:?}");
        let want = first * SR as f64;
        assert!((g.downbeat - want).abs() < 0.005 * SR as f64, "{bpm} BPM: downbeat {} s, want {first} s ({g:?})", g.downbeat / SR as f64);
    }

    #[test]
    fn click_tracks_at_several_tempos_and_offsets() {
        check(120.0, 0.0);
        check(92.0, 0.25);
        check(128.5, 0.731);
        check(140.0, 1.0);
        check(150.0, 0.11);
        check(100.0, 1.8);
        check(110.0, 0.05);
    }

    #[test]
    fn hint_picks_the_octave() {
        let v = drums(128.0, 12.0, 0.0);
        let g = track(&v, None, SR, Some(64.0)).unwrap();
        assert!((g.bpm - 64.0).abs() < 0.05, "{g:?}");
    }

    #[test]
    fn silence_and_short_audio_have_no_beat() {
        assert_eq!(track(&vec![0.0; 44100 * 4], None, SR, None), None);
        assert_eq!(track(&drums(120.0, 1.0, 0.0), None, SR, None), None);
    }

    #[test]
    fn grid_regions_and_divisions() {
        let g = BeatGrid::new(120.0, 48000.0, 1000.0);
        assert_eq!(g.bar(), 96000.0);
        assert_eq!(g.bar_region(1000 + 96000 * 3 + 500), Some((1000, 1000 + 96000 * 3, 3)));
        // A bar a little short still counts, clamped to the file.
        assert_eq!(g.bar_region(1000 + 96000 * 2 - 900), Some((1000, 1000 + 96000 * 2 - 900, 2)));
        assert_eq!(g.bar_region(50000), None);
        assert_eq!(g.nearest_bar(60000.0), 97000.0);
        assert_eq!(g.divisions(0, 48000, 0.25), (0..8).map(|k| k * 6000).collect::<Vec<u32>>());
    }
}
