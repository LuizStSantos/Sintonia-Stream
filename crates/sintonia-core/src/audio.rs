//! Estruturas de áudio: buffer circular com controle de jitter, controles por
//! entrada (volume/mute) e medidores de nível.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use parking_lot::Mutex;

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
    /// Entrada silenciada (botão "M" do vMix).
    pub muted: AtomicBool,
    /// Se verdadeiro, o áudio só sai quando a entrada está no Program
    /// ("áudio segue o vídeo"). Se falso, o áudio está sempre no master.
    pub follow_video: AtomicBool,
    /// Nível medido (pós-volume) para os medidores da interface.
    pub meter: LevelMeter,
    /// O áudio desta fonte é usado por outra entrada (ex.: microfone de uma
    /// câmera): o mixer não o soma por conta própria, para não duplicar.
    pub routed: AtomicBool,
}

impl Default for AudioControls {
    fn default() -> Self {
        Self {
            volume: AtomicF32::new(1.0),
            muted: AtomicBool::new(false),
            follow_video: AtomicBool::new(true),
            meter: LevelMeter::default(),
            routed: AtomicBool::new(false),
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

    pub fn is_routed(&self) -> bool {
        self.routed.load(Ordering::Relaxed)
    }

    pub fn set_routed(&self, routed: bool) {
        self.routed.store(routed, Ordering::Relaxed);
    }

    pub fn follows_video(&self) -> bool {
        self.follow_video.load(Ordering::Relaxed)
    }

    pub fn set_follow_video(&self, follow: bool) {
        self.follow_video.store(follow, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
