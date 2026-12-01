//! Loudness do master: medição ITU-R BS.1770-4 (via `ebur128`), normalização
//! automática lenta e limitador de pico com lookahead.
//!
//! Ordem no mixer:
//! ```text
//! soma das entradas → normalize() → volume/mute/FTB do master → limit_and_measure() → saídas
//! ```

use std::collections::VecDeque;
use std::time::Instant;

use ebur128::{EbuR128, Mode};
use sintonia_core::AUDIO_FORMAT;
use sintonia_core::loudness::{LoudnessConfig, LoudnessMode, LoudnessStatus};

/// Abaixo disto (loudness de curto prazo) consideramos silêncio: o ganho é mantido.
const SILENCE_GATE_LUFS: f64 = -45.0;
/// Limites do ganho automático.
const MAX_GAIN_DB: f32 = 15.0;
/// Velocidade da normalização: sobe devagar, desce um pouco mais rápido.
const GAIN_UP_DB_PER_S: f32 = 0.5;
const GAIN_DOWN_DB_PER_S: f32 = 2.0;
/// Lookahead do limitador (5 ms a 48 kHz).
const LOOKAHEAD: usize = 240;
/// Margem abaixo do pico real máximo (o limitador age sobre amostras).
const TRUE_PEAK_MARGIN_DB: f32 = 0.3;
/// Constante de tempo do release do limitador.
const RELEASE_S: f32 = 0.15;

fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn valid(v: Result<f64, ebur128::Error>) -> Option<f32> {
    v.ok()
        .filter(|x| x.is_finite() && *x > -70.0)
        .map(|x| x as f32)
}

/// Limitador de pico com lookahead (atraso constante de [`LOOKAHEAD`] amostras).
struct Limiter {
    delay: VecDeque<[f32; 2]>,
    /// Deque monotônica (índice, ganho necessário) para o mínimo deslizante.
    window: VecDeque<(u64, f32)>,
    index: u64,
    envelope: f32,
    attack: f32,
    release: f32,
}

impl Limiter {
    fn new() -> Self {
        let rate = AUDIO_FORMAT.sample_rate as f32;
        Self {
            delay: std::iter::repeat_n([0.0; 2], LOOKAHEAD).collect(),
            window: VecDeque::with_capacity(LOOKAHEAD + 1),
            index: 0,
            envelope: 1.0,
            attack: 1.0 - (-4.0 / LOOKAHEAD as f32).exp(),
            release: 1.0 - (-1.0 / (RELEASE_S * rate)).exp(),
        }
    }

    /// Processa o bloco no lugar. `ceiling = None` só atrasa (sem limitar),
    /// mantendo a latência constante ao ligar/desligar o limitador.
    fn process(&mut self, block: &mut [f32], ceiling: Option<f32>) {
        let limit = ceiling.unwrap_or(f32::INFINITY);
        for frame in block.chunks_exact_mut(2) {
            let input = [frame[0], frame[1]];
            let peak = input[0].abs().max(input[1].abs());
            let required = if peak > limit { limit / peak } else { 1.0 };

            while self.window.back().is_some_and(|&(_, g)| g >= required) {
                self.window.pop_back();
            }
            self.window.push_back((self.index, required));
            while self
                .window
                .front()
                .is_some_and(|&(i, _)| i + (LOOKAHEAD as u64) < self.index)
            {
                self.window.pop_front();
            }
            let target = self.window.front().map_or(1.0, |&(_, g)| g);
            let coef = if target < self.envelope {
                self.attack
            } else {
                self.release
            };
            self.envelope += (target - self.envelope) * coef;

            self.delay.push_back(input);
            let out = self.delay.pop_front().unwrap_or([0.0; 2]);
            for (dst, src) in frame.iter_mut().zip(out) {
                let v = src * self.envelope;
                // Segurança final: nenhuma amostra passa do teto.
                *dst = if limit.is_finite() {
                    v.clamp(-limit, limit)
                } else {
                    v
                };
            }
            self.index += 1;
        }
    }
}

/// Processador de loudness do master.
pub(crate) struct LoudnessProcessor {
    config: LoudnessConfig,
    /// Mede o programa ANTES do ganho (controle da normalização).
    control: Option<EbuR128>,
    /// Mede o que realmente sai (exibido na interface).
    meter: Option<EbuR128>,
    gain_db: f32,
    applied_gain: f32,
    limiter: Limiter,
    since: Instant,
}

impl LoudnessProcessor {
    pub(crate) fn new(config: LoudnessConfig) -> Self {
        let channels = AUDIO_FORMAT.channels as u32;
        let rate = AUDIO_FORMAT.sample_rate;
        let control = EbuR128::new(channels, rate, Mode::S).ok();
        let meter = EbuR128::new(
            channels,
            rate,
            Mode::M | Mode::S | Mode::I | Mode::LRA | Mode::TRUE_PEAK | Mode::HISTOGRAM,
        )
        .ok();
        if meter.is_none() {
            tracing::warn!("medidor de loudness indisponível");
        }
        Self {
            config,
            control,
            meter,
            gain_db: 0.0,
            applied_gain: 1.0,
            limiter: Limiter::new(),
            since: Instant::now(),
        }
    }

    pub(crate) fn set_config(&mut self, config: LoudnessConfig) {
        self.config = config;
    }

    /// Zera a medição integrada (LUFS I, LRA e pico real).
    pub(crate) fn reset(&mut self) {
        if let Some(m) = &mut self.meter {
            m.reset();
        }
        self.since = Instant::now();
    }

    /// Normalização: mede o programa e aplica o ganho automático (com rampa).
    pub(crate) fn normalize(&mut self, block: &mut [f32], dt: f32) {
        if let Some(c) = &mut self.control {
            let _ = c.add_frames_f32(block);
        }
        let desired = if self.config.mode.normalizes() {
            match self.control.as_ref().map(EbuR128::loudness_shortterm) {
                Some(Ok(s)) if s.is_finite() && s > SILENCE_GATE_LUFS => Some(
                    (self.config.target.integrated_lufs - s as f32)
                        .clamp(-MAX_GAIN_DB, MAX_GAIN_DB),
                ),
                // Silêncio: mantém o ganho atual (não "puxa" o ruído de fundo).
                _ => None,
            }
        } else {
            Some(0.0)
        };
        if let Some(desired) = desired {
            let rate = if desired > self.gain_db {
                GAIN_UP_DB_PER_S
            } else {
                GAIN_DOWN_DB_PER_S
            };
            // Ao desligar a normalização o ganho volta rápido para 0 dB.
            let rate = if self.config.mode == LoudnessMode::Measure {
                12.0
            } else {
                rate
            };
            let step = rate * dt;
            self.gain_db += (desired - self.gain_db).clamp(-step, step);
        }

        let target = db_to_lin(self.gain_db);
        let frames = block.len() / 2;
        let start = self.applied_gain;
        let delta = (target - start) / frames.max(1) as f32;
        for (i, frame) in block.chunks_exact_mut(2).enumerate() {
            let g = start + delta * i as f32;
            frame[0] *= g;
            frame[1] *= g;
        }
        self.applied_gain = target;
    }

    /// Limitador (se ligado) e medição do que sai.
    pub(crate) fn limit_and_measure(&mut self, block: &mut [f32]) {
        let ceiling = self
            .config
            .mode
            .limits()
            .then(|| db_to_lin(self.config.target.true_peak_dbtp - TRUE_PEAK_MARGIN_DB));
        self.limiter.process(block, ceiling);
        if let Some(m) = &mut self.meter {
            let _ = m.add_frames_f32(block);
        }
    }

    /// Estado atual para a interface.
    pub(crate) fn status(&self) -> LoudnessStatus {
        let mut status = LoudnessStatus {
            gain_db: self.gain_db,
            measuring_for: self.since.elapsed(),
            config: Some(self.config),
            ..LoudnessStatus::default()
        };
        if let Some(m) = &self.meter {
            status.momentary = valid(m.loudness_momentary());
            status.short_term = valid(m.loudness_shortterm());
            status.integrated = valid(m.loudness_global());
            status.range_lu = m
                .loudness_range()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| v as f32);
            let tp = (0..AUDIO_FORMAT.channels as u32)
                .filter_map(|ch| m.true_peak(ch).ok())
                .fold(0.0f64, f64::max);
            status.true_peak_dbtp = (tp > 0.0).then(|| (20.0 * tp.log10()) as f32);
        }
        status
    }
}

impl Default for LoudnessProcessor {
    fn default() -> Self {
        Self::new(LoudnessConfig {
            mode: LoudnessMode::Measure,
            ..LoudnessConfig::default()
        })
    }
}

/// Intervalo de tempo de um bloco de `frames` amostras.
pub(crate) fn block_seconds(frames: usize) -> f32 {
    frames as f32 / AUDIO_FORMAT.sample_rate as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use sintonia_core::loudness::{LoudnessStandard, LoudnessTarget};

    /// Seno estéreo de 1 kHz com amplitude de pico `amp`, em blocos de 1/30 s.
    fn sine_blocks(amp: f32, seconds: f32) -> Vec<Vec<f32>> {
        let rate = AUDIO_FORMAT.sample_rate as f32;
        let block = 1600;
        let total = (seconds * rate) as usize;
        let mut n = 0usize;
        let mut out = Vec::new();
        while n < total {
            let mut b = Vec::with_capacity(block * 2);
            for i in 0..block {
                let s = amp * ((n + i) as f32 * 1000.0 * std::f32::consts::TAU / rate).sin();
                b.push(s);
                b.push(s);
            }
            n += block;
            out.push(b);
        }
        out
    }

    fn config(mode: LoudnessMode, target: f32) -> LoudnessConfig {
        LoudnessConfig {
            standard: LoudnessStandard::Custom,
            target: LoudnessTarget::new(target, -1.0, 1.0),
            mode,
        }
    }

    #[test]
    fn measures_stereo_sine_near_its_level() {
        // Seno estéreo de 1 kHz a −20 dBFS de pico ≈ −20 LUFS (BS.1770).
        let mut p = LoudnessProcessor::new(config(LoudnessMode::Measure, -16.0));
        for mut b in sine_blocks(0.1, 5.0) {
            p.normalize(&mut b, block_seconds(1600));
            p.limit_and_measure(&mut b);
        }
        let st = p.status();
        let i = st.integrated.expect("integrado");
        assert!((i + 20.0).abs() < 1.0, "integrado {i}");
        assert!(st.gain_db.abs() < 1e-6);
        let tp = st.true_peak_dbtp.expect("pico real");
        assert!((tp + 20.0).abs() < 0.6, "pico real {tp}");
    }

    #[test]
    fn normalization_moves_gain_slowly_towards_target() {
        let mut p = LoudnessProcessor::new(config(LoudnessMode::Normalize, -16.0));
        let blocks = sine_blocks(0.1, 12.0);
        for (k, mut b) in blocks.into_iter().enumerate() {
            p.normalize(&mut b, block_seconds(1600));
            p.limit_and_measure(&mut b);
            if k == 30 {
                // Depois de 1 s o ganho ainda está subindo devagar (≤ 0,5 dB/s).
                assert!(p.status().gain_db <= 0.55, "{}", p.status().gain_db);
            }
        }
        let g = p.status().gain_db;
        assert!((g - 4.0).abs() < 0.5, "ganho final {g}");
    }

    #[test]
    fn limiter_holds_peaks_below_ceiling() {
        let mut p = LoudnessProcessor::new(config(LoudnessMode::NormalizeAndLimit, -40.0));
        let ceiling = db_to_lin(-1.0 - TRUE_PEAK_MARGIN_DB) + 1e-6;
        for mut b in sine_blocks(1.0, 1.0) {
            p.limit_and_measure(&mut b);
            let peak = b.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(peak <= ceiling, "pico {peak} > teto {ceiling}");
        }
    }

    #[test]
    fn limiter_off_only_delays() {
        let mut l = Limiter::new();
        let mut block: Vec<f32> = (0..1000).map(|i| (i as f32) / 1000.0).collect();
        let original = block.clone();
        l.process(&mut block, None);
        // Saída = entrada atrasada em LOOKAHEAD amostras (por canal).
        assert_eq!(block[2 * LOOKAHEAD], original[0]);
        assert_eq!(block[0], 0.0);
    }

    #[test]
    fn silence_keeps_gain() {
        let mut p = LoudnessProcessor::new(config(LoudnessMode::Normalize, -16.0));
        for _ in 0..90 {
            let mut b = vec![0.0f32; 3200];
            p.normalize(&mut b, block_seconds(1600));
        }
        assert!(p.status().gain_db.abs() < 1e-6);
    }
}
