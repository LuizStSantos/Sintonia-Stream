//! Estruturas de áudio: buffer circular com controle de jitter, controles por
//! entrada (volume/mute) e medidores de nível.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::format::AUDIO_FORMAT;

/// Buffer circular de amostras `f32` intercaladas (estéreo).
///
/// O produtor (pipeline GStreamer da entrada) empurra blocos de tamanho
/// variável em tempo real; o mixer puxa um bloco exato por quadro de vídeo.
/// Para absorver o jitter entre os dois, o buffer só começa a entregar dados
/// depois de "escorvado" (`prime_frames` amostras acumuladas). Em caso de
/// falta de dados ele volta a escorvar, evitando estalos contínuos.
#[derive(Debug)]
pub struct AudioRing {
    samples: VecDeque<f32>,
    channels: usize,
    max_frames: usize,
    prime_frames: usize,
    primed: bool,
}

/// Buffer de áudio compartilhado entre threads.
pub type SharedAudioRing = Arc<Mutex<AudioRing>>;

impl AudioRing {
    /// `max_frames`: capacidade máxima (amostras por canal) antes de descartar as mais antigas.
    /// `prime_frames`: latência mínima acumulada antes de começar a entregar áudio.
    pub fn new(channels: usize, max_frames: usize, prime_frames: usize) -> Self {
        Self {
            samples: VecDeque::with_capacity(max_frames * channels),
            channels: channels.max(1),
            max_frames,
            prime_frames,
            primed: false,
        }
    }

    /// Configuração padrão: 500 ms de capacidade e 60 ms de colchão anti-jitter.
    pub fn with_defaults() -> Self {
        let rate = AUDIO_FORMAT.sample_rate as usize;
        Self::new(AUDIO_FORMAT.channels, rate / 2, rate * 60 / 1000)
    }

    /// Cria já embrulhado em `Arc<Mutex<_>>`.
    pub fn shared() -> SharedAudioRing {
        Arc::new(Mutex::new(Self::with_defaults()))
    }

    /// Amostras disponíveis por canal.
    pub fn available_frames(&self) -> usize {
        self.samples.len() / self.channels
    }

    /// Adiciona amostras intercaladas. Se ultrapassar a capacidade, descarta
    /// as mais antigas (o produtor está adiantado em relação ao mixer).
    pub fn push(&mut self, interleaved: &[f32]) {
        self.samples.extend(interleaved.iter().copied());
        let max = self.max_frames * self.channels;
        if self.samples.len() > max {
            let excess = self.samples.len() - max;
            // Mantém o alinhamento de canais.
            let excess = excess.div_ceil(self.channels) * self.channels;
            self.samples.drain(..excess.min(self.samples.len()));
        }
    }

    /// Preenche `out` (intercalado) com o próximo bloco. Faltando dados,
    /// completa com silêncio. Retorna quantas amostras por canal eram reais.
    pub fn pull(&mut self, out: &mut [f32]) -> usize {
        let wanted_frames = out.len() / self.channels;
        if !self.primed {
            if self.available_frames() >= wanted_frames + self.prime_frames {
                self.primed = true;
            } else {
                out.fill(0.0);
                return 0;
            }
        }
        let frames = wanted_frames.min(self.available_frames());
        let n = frames * self.channels;
        for (dst, src) in out.iter_mut().zip(self.samples.drain(..n)) {
            *dst = src;
        }
        out[n..].fill(0.0);
        if frames < wanted_frames {
            self.primed = false;
        }
        frames
    }

    /// Descarta tudo (ex.: após um seek).
    pub fn clear(&mut self) {
        self.samples.clear();
        self.primed = false;
    }
}

/// Pico absoluto por canal (estéreo) de um bloco intercalado.
pub fn peak_levels(interleaved: &[f32]) -> [f32; 2] {
    let mut peaks = [0.0f32; 2];
    for frame in interleaved.chunks_exact(2) {
        peaks[0] = peaks[0].max(frame[0].abs());
        peaks[1] = peaks[1].max(frame[1].abs());
    }
    peaks
}

/// Converte amplitude linear para dBFS (limitado a -96 dB).
pub fn linear_to_db(value: f32) -> f32 {
    if value <= 0.000_016 {
        -96.0
    } else {
        20.0 * value.log10()
    }
}

/// Converte dBFS para amplitude linear.
pub fn db_to_linear(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// `f32` atômico (armazenado como bits em `AtomicU32`).
#[derive(Default)]
pub struct AtomicF32(AtomicU32);

impl fmt::Debug for AtomicF32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.get())
    }
}

impl AtomicF32 {
    pub fn new(value: f32) -> Self {
        Self(AtomicU32::new(value.to_bits()))
    }

    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    pub fn set(&self, value: f32) {
        self.0.store(value.to_bits(), Ordering::Relaxed);
    }
}

/// Medidor de pico estéreo com decaimento suave (para VU na interface).
#[derive(Debug, Default)]
pub struct LevelMeter {
    left: AtomicF32,
    right: AtomicF32,
}

impl LevelMeter {
    /// Fator de decaimento por atualização (~ -20 dB/s a 30 fps).
    const DECAY: f32 = 0.92;

    /// Atualiza com os picos do bloco mais recente.
    pub fn update(&self, peaks: [f32; 2]) {
        self.left.set(peaks[0].max(self.left.get() * Self::DECAY));
        self.right.set(peaks[1].max(self.right.get() * Self::DECAY));
    }

    /// Níveis lineares atuais `[esquerdo, direito]`.
    pub fn levels(&self) -> [f32; 2] {
        [self.left.get(), self.right.get()]
    }

    pub fn reset(&self) {
        self.left.set(0.0);
        self.right.set(0.0);
    }
}

/// Controles de áudio de uma entrada, compartilhados entre UI, engine e mixer.
#[derive(Debug)]
pub struct AudioControls {
    /// Ganho linear (1.0 = 0 dB).
    pub volume: AtomicF32,
    /// Ganho de entrada (linear; 1.0 = 0 dB), antes do volume — para
    /// microfone fraco. Também vale na gravação do MultiCorder.
    pub gain: AtomicF32,
    /// Como os canais chegam (ver [`ChannelMode`]); também vale no MultiCorder.
    pub channels: AtomicU8,
    /// Entrada silenciada (botão "M" do vMix).
    pub muted: AtomicBool,
    /// Se verdadeiro, o áudio só sai quando a entrada está no Program
    /// ("áudio segue o vídeo"). Se falso, o áudio está sempre no master.
    pub follow_video: AtomicBool,
    /// Nível medido (pós-volume) para os medidores da interface.
    pub meter: LevelMeter,
}

impl Default for AudioControls {
    fn default() -> Self {
        Self {
            volume: AtomicF32::new(1.0),
            gain: AtomicF32::new(1.0),
            channels: AtomicU8::new(ChannelMode::Estereo as u8),
            muted: AtomicBool::new(false),
            follow_video: AtomicBool::new(true),
            meter: LevelMeter::default(),
        }
    }
}

impl AudioControls {
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    pub fn follows_video(&self) -> bool {
        self.follow_video.load(Ordering::Relaxed)
    }

    pub fn set_follow_video(&self, follow: bool) {
        self.follow_video.store(follow, Ordering::Relaxed);
    }

    /// Ganho de entrada em dB (0 a [`MAX_GAIN_DB`]).
    pub fn gain_db(&self) -> f32 {
        20.0 * self.gain.get().max(1e-6).log10()
    }

    pub fn set_gain_db(&self, db: f32) {
        let db = if db.is_finite() { db } else { 0.0 };
        self.gain.set(10f32.powf(db.clamp(0.0, MAX_GAIN_DB) / 20.0));
    }

    pub fn channel_mode(&self) -> ChannelMode {
        ChannelMode::from_u8(self.channels.load(Ordering::Relaxed))
    }

    pub fn set_channel_mode(&self, mode: ChannelMode) {
        self.channels.store(mode as u8, Ordering::Relaxed);
    }

    /// Canais e ganho de entrada num bloco intercalado (antes do volume).
    pub fn prepare(&self, samples: &mut [f32]) {
        self.channel_mode().apply(samples);
        let gain = self.gain.get();
        if gain != 1.0 {
            for s in samples {
                *s *= gain;
            }
        }
    }
}

/// Ganho de entrada máximo (como no vMix).
pub const MAX_GAIN_DB: f32 = 24.0;

/// Como os canais da entrada chegam ao mix — ex.: microfone ligado só no lado
/// esquerdo da placa vira som nos dois lados.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum ChannelMode {
    /// Como vem (esquerdo no esquerdo, direito no direito).
    #[default]
    Estereo = 0,
    /// O esquerdo nos dois lados (o direito é descartado).
    EsquerdoNosDois = 1,
    /// O direito nos dois lados (o esquerdo é descartado).
    DireitoNosDois = 2,
    /// Os dois somados, iguais nos dois lados.
    Mono = 3,
    /// Troca esquerdo e direito.
    Inverter = 4,
}

impl ChannelMode {
    pub const ALL: [Self; 5] = [
        Self::Estereo,
        Self::EsquerdoNosDois,
        Self::DireitoNosDois,
        Self::Mono,
        Self::Inverter,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Estereo => "Estéreo (como vem)",
            Self::EsquerdoNosDois => "Esquerdo nos dois lados",
            Self::DireitoNosDois => "Direito nos dois lados",
            Self::Mono => "Mono (os dois somados)",
            Self::Inverter => "Inverter esquerdo e direito",
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::EsquerdoNosDois,
            2 => Self::DireitoNosDois,
            3 => Self::Mono,
            4 => Self::Inverter,
            _ => Self::Estereo,
        }
    }

    /// Aplica num bloco estéreo intercalado (E, D, E, D…).
    pub fn apply(self, samples: &mut [f32]) {
        if self == Self::Estereo || AUDIO_FORMAT.channels != 2 {
            return;
        }
        for frame in samples.chunks_exact_mut(2) {
            let (l, r) = (frame[0], frame[1]);
            let (nl, nr) = match self {
                Self::Estereo => (l, r),
                Self::EsquerdoNosDois => (l, l),
                Self::DireitoNosDois => (r, r),
                Self::Mono => {
                    let m = (l + r) * 0.5;
                    (m, m)
                }
                Self::Inverter => (r, l),
            };
            frame[0] = nl;
            frame[1] = nr;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_modes_and_gain() {
        let block = [0.4, 0.0, 0.2, -0.2];
        let run = |mode: ChannelMode| {
            let mut b = block;
            mode.apply(&mut b);
            b
        };
        assert_eq!(run(ChannelMode::Estereo), block);
        assert_eq!(run(ChannelMode::EsquerdoNosDois), [0.4, 0.4, 0.2, 0.2]);
        assert_eq!(run(ChannelMode::DireitoNosDois), [0.0, 0.0, -0.2, -0.2]);
        assert_eq!(run(ChannelMode::Mono), [0.2, 0.2, 0.0, 0.0]);
        assert_eq!(run(ChannelMode::Inverter), [0.0, 0.4, -0.2, 0.2]);
        let c = AudioControls::default();
        assert_eq!(c.channel_mode(), ChannelMode::Estereo);
        c.set_channel_mode(ChannelMode::Mono);
        assert_eq!(c.channel_mode(), ChannelMode::Mono);
        c.set_gain_db(6.0);
        assert!((c.gain_db() - 6.0).abs() < 0.01);
        c.set_gain_db(99.0);
        assert!((c.gain_db() - MAX_GAIN_DB).abs() < 0.01);
        c.set_gain_db(f32::NAN);
        assert!(c.gain_db().abs() < 0.01);
        let mut b = [0.1f32, 0.3];
        c.set_channel_mode(ChannelMode::EsquerdoNosDois);
        c.set_gain_db(20.0);
        c.prepare(&mut b);
        assert!(
            (b[0] - 1.0).abs() < 1e-4 && (b[1] - 1.0).abs() < 1e-4,
            "{b:?}"
        );
    }

    #[test]
    fn ring_waits_for_priming_then_delivers() {
        let mut ring = AudioRing::new(2, 1000, 4);
        let mut out = [1.0f32; 4]; // 2 amostras por canal
        ring.push(&[0.5; 8]); // 4 por canal: ainda não escorvou (precisa 2 + 4)
        assert_eq!(ring.pull(&mut out), 0);
        assert!(out.iter().all(|s| *s == 0.0));
        ring.push(&[0.5; 4]); // 6 por canal
        assert_eq!(ring.pull(&mut out), 2);
        assert!(out.iter().all(|s| *s == 0.5));
    }

    #[test]
    fn ring_underrun_pads_with_silence_and_reprimes() {
        let mut ring = AudioRing::new(2, 1000, 0);
        ring.push(&[0.25; 6]); // 3 amostras por canal
        let mut out = [1.0f32; 4];
        assert_eq!(ring.pull(&mut out), 2);
        // Sobrou 1 amostra: entrega e completa com silêncio.
        assert_eq!(ring.pull(&mut out), 1);
        assert_eq!(out, [0.25, 0.25, 0.0, 0.0]);
        // Depois do underrun precisa escorvar de novo.
        ring.push(&[0.5; 2]);
        assert_eq!(ring.pull(&mut out), 0);
    }

    #[test]
    fn ring_drops_oldest_when_full() {
        let mut ring = AudioRing::new(2, 2, 0);
        ring.push(&[1.0, 1.0, 2.0, 2.0, 3.0, 3.0]);
        assert_eq!(ring.available_frames(), 2);
        let mut out = [0.0f32; 4];
        ring.pull(&mut out);
        assert_eq!(out, [2.0, 2.0, 3.0, 3.0]);
    }

    #[test]
    fn peaks_and_db() {
        assert_eq!(peak_levels(&[0.1, -0.5, -0.3, 0.2]), [0.3, 0.5]);
        assert!((linear_to_db(1.0)).abs() < 1e-6);
        assert!((db_to_linear(-6.0) - 0.501).abs() < 0.01);
        assert_eq!(linear_to_db(0.0), -96.0);
    }

    #[test]
    fn meter_decays() {
        let m = LevelMeter::default();
        m.update([1.0, 0.5]);
        m.update([0.0, 0.0]);
        let [l, r] = m.levels();
        assert!(l < 1.0 && l > 0.9);
        assert!(r < 0.5 && r > 0.4);
    }
}
