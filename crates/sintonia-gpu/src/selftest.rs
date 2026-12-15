//! Teste da placa: o mesmo Fade na placa e no processador, comparado ponto a
//! ponto e cronometrado. É o botão "Testar a placa" e o teste do CI.

use std::time::Instant;

use sintonia_core::VideoFrame;

use crate::GpuResult;
use crate::adapter::GpuAdapter;
use crate::blend::GpuContext;

/// Diferença aceita por canal (0–255) entre placa e processador.
pub const TOLERANCE: u8 = 1;

/// Resultado do teste da placa.
#[derive(Debug, Clone, PartialEq)]
pub struct SelfTestReport {
    pub adapter: GpuAdapter,
    pub width: u32,
    pub height: u32,
    /// Quadros medidos (fora o primeiro, que prepara a placa).
    pub frames: u32,
    /// Média por quadro na placa, contando enviar os dois quadros e ler o
    /// resultado de volta (o pior caso; no mixer a leitura fica para o
    /// quadro seguinte).
    pub gpu_ms: f32,
    /// O mesmo Fade no processador.
    pub cpu_ms: f32,
    /// Maior diferença num canal entre os dois resultados.
    pub max_diff: u8,
}

impl SelfTestReport {
    /// Placa e processador deram o mesmo resultado (dentro da tolerância).
    pub fn passed(&self) -> bool {
        self.max_diff <= TOLERANCE
    }
}

/// Faz o Fade de dois quadros de teste `width`×`height` `frames` vezes na
/// placa e no processador (`cpu`, o `blend` do mixer) e compara. **Espera a
/// placa**: rode numa thread própria.
pub fn self_test(
    ctx: &GpuContext,
    width: u32,
    height: u32,
    frames: u32,
    cpu: impl Fn(&VideoFrame, &VideoFrame, f32) -> VideoFrame,
) -> GpuResult<SelfTestReport> {
    let frames = frames.max(1);
    let a = test_pattern(width, height, 1);
    let b = test_pattern(width, height, 2);
    let mut blender = ctx.blender(width, height)?;

    // O primeiro quadro prepara a placa (shader, memória): fica fora da conta.
    let mut max_diff = 0u8;
    let mut gpu_s = 0.0f64;
    let mut cpu_s = 0.0f64;
    for i in 0..=frames {
        // Pesos variados, incluindo as pontas (0 e 1).
        let t = i as f32 / frames as f32;
        let start = Instant::now();
        let on_gpu = blender.blend(ctx, &a, &b, t)?;
        let gpu = start.elapsed().as_secs_f64();
        let start = Instant::now();
        let on_cpu = cpu(&a, &b, t);
        let cpu_t = start.elapsed().as_secs_f64();
        if i > 0 {
            gpu_s += gpu;
            cpu_s += cpu_t;
        }
        max_diff = max_diff.max(diff(&on_gpu, &on_cpu));
    }
    let report = SelfTestReport {
        adapter: ctx.adapter().clone(),
        width,
        height,
        frames,
        gpu_ms: (gpu_s * 1000.0 / f64::from(frames)) as f32,
        cpu_ms: (cpu_s * 1000.0 / f64::from(frames)) as f32,
        max_diff,
    };
    tracing::info!(
        "teste da placa {} ({}): {}×{}, placa {:.2} ms, processador {:.2} ms, diferença {}",
        report.adapter.name,
        report.adapter.api,
        width,
        height,
        report.gpu_ms,
        report.cpu_ms,
        max_diff
    );
    Ok(report)
}

/// Maior diferença por canal (255 se os tamanhos não batem).
fn diff(a: &VideoFrame, b: &VideoFrame) -> u8 {
    if a.data().len() != b.data().len() {
        return u8::MAX;
    }
    a.data()
        .iter()
        .zip(b.data())
        .map(|(&x, &y)| x.abs_diff(y))
        .max()
        .unwrap_or(0)
}

/// Quadro de teste com todos os valores de 0 a 255 em todos os canais (ruído
/// determinístico): pega erro de arredondamento e de linha trocada.
pub fn test_pattern(width: u32, height: u32, seed: u32) -> VideoFrame {
    let mut state = seed.wrapping_mul(0x9E37_79B9) | 1;
    let len = width as usize * height as usize * 4;
    let mut data = Vec::with_capacity(len);
    for _ in 0..len {
        // xorshift32
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        data.push((state >> 24) as u8);
    }
    VideoFrame::new(width, height, data).unwrap_or_else(|_| VideoFrame::black(width, height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GpuSettings, choose, scan};

    /// No CI (`SINTONIA_GPU_OBRIGATORIA=1`) a placa tem de existir, nem que
    /// seja por software (lavapipe/WARP/llvmpipe). Fora dele, sem placa o
    /// teste só avisa.
    fn required() -> bool {
        std::env::var_os("SINTONIA_GPU_OBRIGATORIA").is_some_and(|v| v != "0")
    }

    #[test]
    fn gpu_fade_matches_the_cpu_point_by_point() {
        let found = scan();
        // Para o teste vale qualquer placa, até a por software.
        let index = choose(found.adapters(), &GpuSettings::default())
            .index
            .or_else(|| (!found.adapters().is_empty()).then_some(0));
        let Some(index) = index else {
            assert!(!required(), "nenhuma placa de vídeo (nem por software)");
            eprintln!("sem placa de vídeo: teste pulado");
            return;
        };
        let ctx = match found.open(index) {
            Ok(ctx) => ctx,
            Err(e) => {
                assert!(!required(), "{e}");
                eprintln!("placa não abriu ({e}): teste pulado");
                return;
            }
        };
        // Tamanho ímpar (linha que não é múltipla de 256 bytes) e 1080p.
        for (w, h) in [(333, 77), (1920, 1080)] {
            let r = self_test(&ctx, w, h, 4, sintonia_mixer::compose::blend).expect("teste");
            eprintln!(
                "{} [{}] {w}×{h}: placa {:.2} ms, processador {:.2} ms, diferença {}",
                r.adapter.name,
                r.adapter.detail(),
                r.gpu_ms,
                r.cpu_ms,
                r.max_diff
            );
            assert!(r.passed(), "placa e processador diferem: {}", r.max_diff);
        }
        // Quadro do tamanho errado vira erro, não pânico.
        let mut b = ctx.blender(64, 64).expect("blender");
        let small = test_pattern(32, 32, 3);
        assert!(b.blend(&ctx, &small, &small, 0.5).is_err());
        assert!(ctx.blender(0, 10).is_err());
    }

    #[test]
    fn pattern_covers_every_value() {
        let f = test_pattern(64, 64, 7);
        let mut seen = [false; 256];
        for &v in f.data() {
            seen[usize::from(v)] = true;
        }
        assert!(seen.iter().all(|&s| s));
        assert_ne!(test_pattern(8, 8, 1), test_pattern(8, 8, 2));
    }
}
