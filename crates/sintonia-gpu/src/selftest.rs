//! Teste da placa: o mesmo Fade na placa e no processador, comparado ponto a
//! ponto e cronometrado. É o botão "Testar a placa" e o teste do CI.

use std::sync::Arc;
use std::time::Instant;

use sintonia_core::look::{InputLook, KeyMode};
use sintonia_core::source_yuv::{Field, Fit, SourceLayout, SourcePlane, SourceYuv, YuvRange};
use sintonia_core::vertical::{VerticalModel, VerticalSettings, vertical_format};
use sintonia_core::{
    TransitionKind, VideoFormat, VideoFrame, YuvFormat, YuvFrame, YuvLayout, YuvMatrix,
};
use sintonia_mixer::compositor::render_cpu;
use sintonia_mixer::{
    ALL_OVERLAYS, BaseJob, Compositor, FrameJob, FrameOutput, LayerJob, VerticalFrame, VerticalJob,
};

use crate::adapter::GpuAdapter;
use crate::blend::GpuContext;
use crate::screen::ScreenMonitor;
use crate::{GpuError, GpuResult};

/// Diferença aceita por canal (0–255) entre placa e processador.
pub const TOLERANCE: u8 = 1;

/// Diferença aceita nas entradas que a placa converte (YUV de origem) e
/// ajusta (cor, key, zoom): a conta é em ponto flutuante, e a placa pode
/// arredondar um pouco diferente.
pub const LOOK_TOLERANCE: u8 = 2;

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
    /// Maior diferença nas entradas convertidas e ajustadas pela placa, como
    /// aparece (alfa e cor multiplicada pelo alfa).
    pub look_diff: u8,
}

impl SelfTestReport {
    /// Placa e processador deram o mesmo resultado (dentro da tolerância).
    pub fn passed(&self) -> bool {
        self.max_diff <= TOLERANCE && self.look_diff <= LOOK_TOLERANCE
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
        look_diff: 0,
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

/// O teste do botão "Testar a placa" com o mixer na placa (fase 3):
///
/// - todos os desenhos do mixer (cada transição, cada efeito de camada, FTB e
///   a gravação limpa) no tamanho do projeto, na placa e no processador,
///   comparados ponto a ponto, e cada um também convertido para NV12 (o que
///   vai para os encoders);
/// - uma câmera em NV12 menor que o projeto (a placa converte e encaixa) e
///   os ajustes de imagem das entradas (cor, chroma e luma key, zoom), que a
///   placa aplica;
/// - a saída vertical 9:16 nos três modelos (inteira em RGBA e NV12, e a
///   prévia da tela), com o mesmo plano do processador;
/// - o tempo de um quadro típico (Fade com uma camada por cima), com quadros
///   novos a cada vez como os de uma câmera, esperando a placa.
///
/// **Espera a placa**: rode numa thread própria.
pub fn self_test_mixer(
    ctx: GpuContext,
    width: u32,
    height: u32,
    frames: u32,
) -> GpuResult<SelfTestReport> {
    let frames = frames.max(1);
    let adapter = ctx.adapter().clone();
    let mut gpu = ctx.into_compositor(width, height)?;
    let pattern = |seed| Arc::new(test_pattern(width, height, seed));
    let (a, b, logo) = (pattern(1), pattern(2), pattern(3));
    let kinds = [
        TransitionKind::Cut,
        TransitionKind::Fade,
        TransitionKind::Wipe,
        TransitionKind::Slide,
        TransitionKind::Zoom,
    ];
    // O que as saídas pedem: NV12 (encoders, também na gravação limpa),
    // UYVY (NDI, SDI) e v210 (SDI de 10 bits, em 4K).
    let nv12 = YuvFormat::new(YuvLayout::Nv12, YuvMatrix::for_height(height));
    let uyvy = YuvFormat::new(YuvLayout::Uyvy, YuvMatrix::gstreamer_default(height));
    let v210 = YuvFormat::new(YuvLayout::V210, YuvMatrix::Bt2020);
    let job = |base, layers, ftb, variants: Vec<u8>| FrameJob {
        index: 0,
        preview: Arc::clone(&b),
        preview_layers: vec![Arc::clone(&logo)],
        base,
        layers,
        ftb,
        yuv: [
            (ALL_OVERLAYS, nv12),
            (ALL_OVERLAYS, uyvy),
            (ALL_OVERLAYS, v210),
        ]
        .into_iter()
        .chain(variants.iter().map(|&m| (m, nv12)))
        .collect(),
        variants,
        verticals: Vec::new(),
        rgba_preview: true,
        rgba_program: true,
    };
    let layer = |kind, level| LayerJob {
        channel: 0,
        frame: Arc::clone(&logo),
        kind,
        level,
    };

    // Tudo o que o mixer desenha.
    let mut jobs = Vec::new();
    for kind in kinds {
        for t in [0.25, 0.5, 0.8] {
            let base = BaseJob::Transition {
                kind,
                from: Arc::clone(&a),
                to: Arc::clone(&b),
                t,
            };
            jobs.push(job(base, Vec::new(), 0.0, Vec::new()));
        }
        for level in [0.3, 0.7, 1.0] {
            let base = BaseJob::Single(Arc::clone(&a));
            jobs.push(job(base, vec![layer(kind, level)], 0.3, vec![0]));
        }
    }
    // Uma entrada sozinha no ar: só a conversão para YUV.
    jobs.push(job(
        BaseJob::Single(Arc::clone(&a)),
        Vec::new(),
        0.0,
        Vec::new(),
    ));
    // A saída vertical 9:16 nos três modelos (o Fundo da marca com arte),
    // inteira em RGBA e em NV12 e a prévia da tela; uma sem a camada 1.
    let vertical = vertical_format(&VideoFormat::new(width, height, 30, 1));
    let art = Arc::new(test_pattern(vertical.width / 2, vertical.height / 2, 5));
    for (n, model) in VerticalModel::ALL.into_iter().enumerate() {
        let look = VerticalSettings {
            enabled: true,
            model,
            ..VerticalSettings::default()
        };
        let vjob = VerticalJob {
            width: vertical.width,
            height: vertical.height,
            look,
            art: Some(Arc::clone(&art)),
            yuv: vec![YuvFormat::new(
                YuvLayout::Nv12,
                YuvMatrix::for_height(vertical.height),
            )],
            rgba: true,
            preview: Some(((vertical.width / 3) & !1, (vertical.height / 3) & !1)),
        };
        let mut j = job(
            BaseJob::Single(Arc::clone(&a)),
            vec![layer(TransitionKind::Cut, 1.0)],
            0.0,
            Vec::new(),
        );
        j.yuv.clear();
        j.verticals = vec![(if n == 1 { 0 } else { ALL_OVERLAYS }, Arc::new(vjob))];
        jobs.push(j);
    }
    // As entradas que a placa converte e ajusta (conta em ponto flutuante):
    // uma câmera em NV12 com metade do tamanho (converte e encaixa), uma
    // placa de captura em 1080i (UYVY, os dois campos, desentrelaçados) e os
    // ajustes de imagem, na própria entrada e na câmera.
    let ordinary = jobs.len();
    let camera = nv12_camera(width, height);
    let fields = interlaced_capture(width, height);
    for cam in camera.iter().chain(fields.iter().flatten()) {
        let mut j = job(
            BaseJob::Single(Arc::clone(cam)),
            Vec::new(),
            0.0,
            Vec::new(),
        );
        j.preview = Arc::clone(cam);
        j.yuv.clear();
        jobs.push(j);
    }
    for look in test_looks() {
        for raw in std::iter::once(&a).chain(camera.as_ref()) {
            let adjusted = VideoFrame::adjusted(Arc::clone(raw), look);
            let mut j = job(
                BaseJob::Single(Arc::clone(&adjusted)),
                Vec::new(),
                0.0,
                Vec::new(),
            );
            j.preview = adjusted;
            j.yuv.clear();
            jobs.push(j);
        }
    }
    let mut max_diff = 0u8;
    let mut look_diff = 0u8;
    let mut expected = Vec::new();
    let mut got = Vec::new();
    // A tela na placa (a janela desenhando nela) também tem de dar o mesmo.
    let screen = gpu.screen();
    for (i, mut j) in jobs.into_iter().enumerate() {
        j.index = i as u64;
        // A placa primeiro: a referência converte e ajusta no processador o
        // mesmo quadro (e a placa não pode ler o resultado dela).
        let reference = j.clone();
        // A vertical sai da combinação de camadas dela, desenhada no
        // processador.
        let verticals: Vec<_> = if j.verticals.is_empty() {
            Vec::new()
        } else {
            let all = render_cpu(&j.for_cpu());
            j.verticals
                .iter()
                .map(|(mask, v)| (Arc::clone(all.variant(*mask)), Arc::clone(v)))
                .collect()
        };
        screen.watch();
        got.extend(gpu.render(j).map_err(GpuError::Rejected)?);
        // Um de cada vez: com 3 na placa o compositor deixa o quadro novo de
        // fora (no ar é o certo; aqui todos têm de ser comparados).
        got.extend(gpu.finish()?);
        let want = render_cpu(&reference);
        if i < ordinary {
            let preview = gpu.screen_frame(ScreenMonitor::Preview)?;
            let program = gpu.screen_frame(ScreenMonitor::Program)?;
            max_diff = max_diff
                .max(diff(&preview, &want.preview))
                .max(diff(&program, &want.program));
        }
        expected.push((want, reference.yuv.clone(), verticals));
    }
    if got.len() != expected.len() {
        return Err(GpuError::Rejected(format!(
            "a placa devolveu {} de {} quadros",
            got.len(),
            expected.len()
        )));
    }
    for out in &got {
        let Some((i, want)) = usize::try_from(out.index)
            .ok()
            .and_then(|i| Some((i, expected.get(i)?)))
        else {
            return Err(GpuError::Rejected("quadro que não foi pedido".to_owned()));
        };
        if i < ordinary {
            max_diff = max_diff.max(output_diff(out, &want.0, &want.1));
            if out.verticals.len() != want.2.len() {
                return Err(GpuError::Rejected("vertical faltando".to_owned()));
            }
            for ((src, v), drawn) in want.2.iter().zip(&out.verticals) {
                max_diff = max_diff.max(vertical_diff(drawn.as_deref(), src, v));
            }
        } else {
            look_diff = look_diff
                .max(shown_diff(&out.program, &want.0.program))
                .max(shown_diff(&out.preview, &want.0.preview));
        }
    }

    // Tempo de um quadro típico, com quadros novos como os de uma câmera.
    let mut gpu_s = 0.0f64;
    let mut cpu_s = 0.0f64;
    for i in 0..=frames {
        let t = (i as f32 + 0.5) / (frames as f32 + 1.0);
        let base = BaseJob::Transition {
            kind: TransitionKind::Fade,
            from: Arc::new((*a).clone()),
            to: Arc::new((*b).clone()),
            t,
        };
        let mut j = job(
            base,
            vec![layer(TransitionKind::Fade, 1.0)],
            0.0,
            Vec::new(),
        );
        j.preview_layers.clear();
        // O tempo é o do desenho, como antes (a conversão já foi conferida).
        j.yuv.clear();
        j.index = u64::from(i);
        let start = Instant::now();
        let want = render_cpu(&j);
        let cpu_t = start.elapsed().as_secs_f64();
        let start = Instant::now();
        let mut out = gpu.render(j).map_err(GpuError::Rejected)?;
        out.extend(gpu.finish()?);
        let gpu_t = start.elapsed().as_secs_f64();
        if i > 0 {
            gpu_s += gpu_t;
            cpu_s += cpu_t;
        }
        for o in &out {
            max_diff = max_diff.max(output_diff(o, &want, &[]));
        }
    }
    let report = SelfTestReport {
        adapter,
        width,
        height,
        frames,
        gpu_ms: (gpu_s * 1000.0 / f64::from(frames)) as f32,
        cpu_ms: (cpu_s * 1000.0 / f64::from(frames)) as f32,
        max_diff,
        look_diff,
    };
    tracing::info!(
        "teste do mixer na placa {} ({}): {}×{}, placa {:.2} ms, processador {:.2} ms, \
         diferença {}, nas entradas convertidas e ajustadas {}",
        report.adapter.name,
        report.adapter.api,
        width,
        height,
        report.gpu_ms,
        report.cpu_ms,
        max_diff,
        look_diff
    );
    Ok(report)
}

/// Maior diferença entre a saída da placa `a` e a do processador `b`
/// (Preview, Program e versões), e entre o YUV da placa e a conversão de
/// referência. `yuv` = combinações pedidas em YUV (faltar uma = 255).
fn output_diff(a: &FrameOutput, b: &FrameOutput, yuv: &[(u8, YuvFormat)]) -> u8 {
    let mut d = diff(&a.preview, &b.preview).max(diff(&a.program, &b.program));
    for (mask, frame) in &b.variants {
        d = d.max(diff(a.variant(*mask), frame));
    }
    for (mask, format) in yuv {
        let reference = YuvFrame::from_rgba(b.variant(*mask), *format);
        d = d.max(a.yuv(*mask, *format).map_or(u8::MAX, |got| {
            if got.data().len() != reference.data().len() {
                return u8::MAX;
            }
            got.data()
                .iter()
                .zip(reference.data())
                .map(|(&x, &y)| x.abs_diff(y))
                .max()
                .unwrap_or(0)
        }));
    }
    d
}

/// A vertical desenhada pela placa contra a do processador a partir de `src`
/// (a combinação de camadas dela). Não desenhada = diferença máxima.
fn vertical_diff(drawn: Option<&VerticalFrame>, src: &VideoFrame, job: &VerticalJob) -> u8 {
    let Some(drawn) = drawn else {
        return u8::MAX;
    };
    let art = job.art.as_deref();
    let want = sintonia_mixer::vertical::render(src, job.width, job.height, &job.look, art);
    let mut d = drawn.rgba.as_ref().map_or(u8::MAX, |got| diff(got, &want));
    for format in &job.yuv {
        let reference = YuvFrame::from_rgba(&want, *format);
        d = d.max(drawn.yuv(*format).map_or(u8::MAX, |got| {
            if got.data().len() != reference.data().len() {
                return u8::MAX;
            }
            got.data()
                .iter()
                .zip(reference.data())
                .map(|(&x, &y)| x.abs_diff(y))
                .max()
                .unwrap_or(0)
        }));
    }
    if let Some((w, h)) = job.preview {
        let want = sintonia_mixer::vertical::render(src, w, h, &job.look, art);
        d = d.max(
            drawn
                .preview
                .as_ref()
                .map_or(u8::MAX, |got| diff(got, &want)),
        );
    }
    d
}

/// Câmera em NV12 com metade do tamanho do projeto (`None` se pequeno demais).
fn nv12_camera(width: u32, height: u32) -> Option<Arc<VideoFrame>> {
    let (w, h) = ((width / 2).max(2), (height / 2).max(2));
    let matrix = YuvMatrix::for_height(h);
    let yuv = YuvFrame::from_rgba(
        &test_pattern(w, h, 4),
        YuvFormat::new(YuvLayout::Nv12, matrix),
    );
    let planes = YuvLayout::Nv12
        .planes(w, h)
        .iter()
        .map(|p| SourcePlane {
            offset: p.offset,
            stride: p.stride,
        })
        .collect();
    let bytes: sintonia_core::frame::SharedBytes = Arc::new(yuv.data().to_vec());
    let source = SourceYuv::new(
        SourceLayout::Nv12,
        (w, h),
        matrix,
        YuvRange::Limited,
        planes,
        bytes,
        (width, height),
        Fit::inside(w, h, (1, 1), (width, height)),
    )
    .ok()?;
    Some(Arc::new(VideoFrame::from_yuv(source)))
}

/// Placa de captura em 1080i: UYVY do tamanho do projeto, com as linhas de
/// cada campo diferentes, nos dois campos (dividem os mesmos bytes, como a
/// entrada publica).
fn interlaced_capture(width: u32, height: u32) -> Option<[Arc<VideoFrame>; 2]> {
    let matrix = YuvMatrix::for_height(height);
    // Linhas pares de um padrão, ímpares de outro: dois instantes num quadro.
    let (a, b) = (
        test_pattern(width, height, 5),
        test_pattern(width, height, 6),
    );
    let row = width as usize * 4;
    let mut woven = a.data().to_vec();
    for (y, line) in woven.chunks_exact_mut(row).enumerate() {
        if y % 2 == 1 {
            line.copy_from_slice(b.data().get(y * row..(y + 1) * row)?);
        }
    }
    let woven = VideoFrame::new(width, height, woven).ok()?;
    let yuv = YuvFrame::from_rgba(&woven, YuvFormat::new(YuvLayout::Uyvy, matrix));
    let planes = YuvLayout::Uyvy
        .planes(width, height)
        .iter()
        .map(|p| SourcePlane {
            offset: p.offset,
            stride: p.stride,
        })
        .collect();
    let bytes: sintonia_core::frame::SharedBytes = Arc::new(yuv.data().to_vec());
    let source = SourceYuv::new(
        SourceLayout::Uyvy,
        (width, height),
        matrix,
        YuvRange::Limited,
        planes,
        bytes,
        (width, height),
        Fit::full((width, height)),
    )
    .ok()?;
    let field = |f| Arc::new(VideoFrame::from_yuv(source.clone().with_field(Some(f))));
    Some([field(Field::Top), field(Field::Bottom)])
}

/// Ajustes de imagem para o teste: cor, chroma key com reflexo, luma key e
/// zoom (sem sair da imagem: o teste compara cada ponto).
fn test_looks() -> Vec<InputLook> {
    let mut colour = InputLook::default();
    colour.colour.brightness = 0.1;
    colour.colour.contrast = 1.2;
    colour.colour.gamma = 1.3;
    colour.colour.saturation = 1.5;
    colour.colour.blue = 0.7;
    colour.colour.opacity = 0.8;
    let mut chroma = InputLook::default();
    chroma.key.mode = KeyMode::Chroma;
    chroma.key.color = [30, 200, 40];
    chroma.key.spill = 0.5;
    let mut luma = InputLook::default();
    luma.key.mode = KeyMode::Luma;
    luma.key.luma_threshold = 0.3;
    luma.key.luma_softness = 0.2;
    let mut zoom = InputLook::default();
    zoom.position.zoom = 1.25;
    zoom.position.pan_x = 0.05;
    zoom.position.mirror = true;
    vec![colour, chroma, luma, zoom]
}

/// Maior diferença como aparece: alfa e cor multiplicada pelo alfa (onde
/// quase some, a cor não importa). 255 se os tamanhos não batem.
fn shown_diff(a: &VideoFrame, b: &VideoFrame) -> u8 {
    if a.data().len() != b.data().len() {
        return u8::MAX;
    }
    let mut worst = 0u32;
    for (p, q) in a.data().chunks_exact(4).zip(b.data().chunks_exact(4)) {
        let (pa, qa) = (u32::from(p[3]), u32::from(q[3]));
        worst = worst.max(pa.abs_diff(qa));
        for c in 0..3 {
            let d = (u32::from(p[c]) * pa).abs_diff(u32::from(q[c]) * qa);
            worst = worst.max(d.div_ceil(255));
        }
    }
    u8::try_from(worst).unwrap_or(u8::MAX)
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
    fn mixer_self_test_passes_on_any_gpu() {
        let found = scan();
        let index = choose(found.adapters(), &GpuSettings::default())
            .index
            .or_else(|| (!found.adapters().is_empty()).then_some(0));
        let Some(ctx) = index.and_then(|i| found.open(i).ok()) else {
            assert!(!required(), "nenhuma placa de vídeo (nem por software)");
            eprintln!("sem placa de vídeo: teste pulado");
            return;
        };
        let r = self_test_mixer(ctx, 320, 180, 3).expect("teste");
        eprintln!(
            "mixer na placa {}: placa {:.2} ms, processador {:.2} ms, diferença {}, \
             entradas convertidas e ajustadas {}",
            r.adapter.name, r.gpu_ms, r.cpu_ms, r.max_diff, r.look_diff
        );
        assert_eq!(r.max_diff, 0, "placa e processador diferem");
        assert!(r.look_diff <= LOOK_TOLERANCE, "entradas na placa diferem");
        assert!(r.passed());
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
