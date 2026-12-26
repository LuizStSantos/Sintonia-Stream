//! Quem desenha cada quadro do mixer (ADR 0006, fase 3): o processador, sempre
//! disponível, ou a placa de vídeo (crate `sintonia-gpu`), escolhida pela engine.
//!
//! A cada quadro o mixer monta um [`FrameJob`] (o que vai no Preview e no
//! Program, sem desenhar nada) e o [`Compositor`] devolve os quadros prontos
//! ([`FrameOutput`]). O processador devolve na hora; a placa, em geral, um
//! quadro depois, porque a thread do mixer não espera a placa. O mixer guarda
//! o áudio de cada quadro até o vídeo dele chegar e entrega os dois juntos às
//! saídas: o som não sai na frente da imagem.

use std::sync::Arc;

use sintonia_core::{TransitionKind, VideoFrame, YuvFormat, YuvFrame};

use crate::compose;
use crate::mixer::ALL_OVERLAYS;
use crate::vertical::{VerticalFrame, VerticalJob};

/// Uma camada de overlay por cima do Program.
#[derive(Debug, Clone)]
pub struct LayerJob {
    /// Camada (0–3): bit `1 << channel` nas máscaras.
    pub channel: usize,
    pub frame: Arc<VideoFrame>,
    /// Efeito de entrada/saída da camada.
    pub kind: TransitionKind,
    /// Ponto do efeito: 0 = fora, 1 = inteira.
    pub level: f32,
}

/// O fundo do Program: uma entrada, ou uma transição entre duas.
#[derive(Debug, Clone)]
pub enum BaseJob {
    Single(Arc<VideoFrame>),
    Transition {
        kind: TransitionKind,
        from: Arc<VideoFrame>,
        to: Arc<VideoFrame>,
        /// Progresso: 0 = só `from`, 1 = só `to`.
        t: f32,
    },
}

/// Tudo o que um quadro precisa para ser desenhado.
#[derive(Debug, Clone)]
pub struct FrameJob {
    /// Índice do quadro desde que o mixer iniciou.
    pub index: u64,
    pub preview: Arc<VideoFrame>,
    /// Camadas mostradas só no Preview, de baixo para cima (inteiras).
    pub preview_layers: Vec<Arc<VideoFrame>>,
    pub base: BaseJob,
    /// Camadas no Output, de baixo para cima.
    pub layers: Vec<LayerJob>,
    /// Fade To Black: 0 = nada, 1 = preto.
    pub ftb: f32,
    /// Combinações de camadas pedidas pelas saídas além do Program inteiro
    /// (gravação limpa), como máscaras de bits.
    pub variants: Vec<u8>,
    /// Combinações (máscaras, [`ALL_OVERLAYS`] = o Program inteiro) que as
    /// saídas querem também em YUV, e em qual formato. Só a placa converte; o
    /// processador deixa a conversão para a saída.
    pub yuv: Vec<(u8, YuvFormat)>,
    /// Verticais 9:16 que a placa desenha, cada uma a partir da combinação de
    /// camadas dela (máscara, como em `yuv`). Só a placa desenha; no
    /// processador, quem pediu desenha a partir do RGBA da combinação.
    pub verticals: Vec<(u8, Arc<VerticalJob>)>,
    /// Alguém precisa do Preview em RGBA neste quadro (a janela no OpenGL,
    /// uma saída que leva o Preview). Senão, na placa, ele não volta para a
    /// memória: a janela mostra a imagem direto da placa e o quadro entregue
    /// é o último lido. O processador sempre entrega os dois.
    pub rgba_preview: bool,
    /// Alguém precisa do Program inteiro em RGBA (uma saída sem YUV, a foto,
    /// a janela no OpenGL). Como em `rgba_preview`.
    pub rgba_program: bool,
}

impl FrameJob {
    /// Nada a desenhar: Preview e Program são as próprias entradas (sem
    /// contar a conversão para YUV das saídas). Entrada crua (YUV de origem
    /// ou ajustes por aplicar) sempre passa pela placa (para virar o RGBA
    /// pronto).
    pub fn is_passthrough(&self) -> bool {
        self.preview_layers.is_empty()
            && !self.preview.is_raw()
            && matches!(&self.base, BaseJob::Single(f) if !f.is_raw())
            && self.layers.is_empty()
            && self.ftb <= 0.0
    }

    /// O mesmo quadro para o processador desenhar (a placa falhou no meio):
    /// as verticais que iam para a placa precisam do RGBA da combinação delas.
    pub fn for_cpu(&self) -> Self {
        let mut job = self.clone();
        for (key, _) in std::mem::take(&mut job.verticals) {
            if key != ALL_OVERLAYS && !job.variants.contains(&key) {
                job.variants.push(key);
            }
        }
        job
    }
}

/// Os quadros prontos de um [`FrameJob`].
#[derive(Debug, Clone)]
pub struct FrameOutput {
    /// O mesmo `index` do trabalho.
    pub index: u64,
    pub preview: Arc<VideoFrame>,
    pub program: Arc<VideoFrame>,
    /// Program com só algumas camadas, um por máscara de `FrameJob::variants`.
    pub variants: Vec<(u8, Arc<VideoFrame>)>,
    /// As combinações de `FrameJob::yuv` que a placa converteu (o formato
    /// está no quadro).
    pub yuv: Vec<(u8, Arc<YuvFrame>)>,
    /// As verticais de `FrameJob::verticals`, na mesma ordem (`None` = a
    /// placa não desenhou essa). Vazio no processador.
    pub verticals: Vec<Option<Arc<VerticalFrame>>>,
}

impl FrameOutput {
    /// O Program com as camadas de `mask` (o inteiro se não foi pedido).
    pub fn variant(&self, mask: u8) -> &Arc<VideoFrame> {
        self.variants
            .iter()
            .find(|(m, _)| *m == mask)
            .map_or(&self.program, |(_, f)| f)
    }

    /// A combinação `mask` no formato `format`, se a placa converteu.
    pub fn yuv(&self, mask: u8, format: YuvFormat) -> Option<&Arc<YuvFrame>> {
        self.yuv
            .iter()
            .find(|(m, f)| *m == mask && f.format() == format)
            .map(|(_, f)| f)
    }
}

/// Quem está desenhando os quadros agora, para a tela.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompositorInfo {
    /// "Processador" ou o nome da placa.
    pub label: String,
    pub on_gpu: bool,
    /// Por que a placa deixou de desenhar (o mixer voltou para o processador).
    pub failure: Option<String>,
}

/// Quem desenha os quadros do mixer.
pub trait Compositor: Send {
    /// Para a tela: "Processador" ou o nome da placa.
    fn label(&self) -> String;

    /// Desenha na placa de vídeo.
    fn on_gpu(&self) -> bool {
        false
    }

    /// Recebe o quadro `job` e devolve, em ordem de `index`, os quadros que
    /// ficaram prontos: no processador, o próprio; na placa, em geral o
    /// anterior. Roda na thread do mixer e **não pode esperar** a placa. Um erro
    /// faz o mixer voltar para o processador (o texto vai para a tela).
    fn render(&mut self, job: FrameJob) -> Result<Vec<FrameOutput>, String>;
}

/// O caminho de sempre, no processador: as funções de [`compose`].
#[derive(Debug, Default)]
pub struct CpuCompositor;

impl Compositor for CpuCompositor {
    fn label(&self) -> String {
        "Processador".to_owned()
    }

    fn render(&mut self, job: FrameJob) -> Result<Vec<FrameOutput>, String> {
        Ok(vec![render_cpu(&job)])
    }
}

/// Desenha `job` no processador. É a referência: a placa tem que dar o mesmo.
pub fn render_cpu(job: &FrameJob) -> FrameOutput {
    let mut preview = Arc::clone(&job.preview);
    for top in &job.preview_layers {
        preview = Arc::new(compose::overlay(&preview, top, 1.0));
    }
    let base = match &job.base {
        BaseJob::Single(frame) => Arc::clone(frame),
        BaseJob::Transition { kind, from, to, t } => compose::compose(*kind, from, to, *t),
    };
    let with = |mask: u8| {
        let mut frame = Arc::clone(&base);
        for layer in &job.layers {
            if mask & (1 << layer.channel) != 0 {
                frame = Arc::new(compose::overlay_effect(
                    &frame,
                    &layer.frame,
                    layer.kind,
                    layer.level,
                ));
            }
        }
        if job.ftb > 0.0 {
            frame = Arc::new(compose::darken(&frame, job.ftb));
        }
        frame
    };
    FrameOutput {
        index: job.index,
        preview,
        program: with(ALL_OVERLAYS),
        variants: job.variants.iter().map(|&m| (m, with(m))).collect(),
        yuv: Vec::new(),
        verticals: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(rgba: [u8; 4]) -> Arc<VideoFrame> {
        Arc::new(VideoFrame::solid(8, 4, rgba))
    }

    #[test]
    fn passthrough_reuses_the_input_frames() {
        let cam = solid([10, 20, 30, 255]);
        let job = FrameJob {
            index: 7,
            preview: Arc::clone(&cam),
            preview_layers: Vec::new(),
            base: BaseJob::Single(Arc::clone(&cam)),
            layers: Vec::new(),
            ftb: 0.0,
            variants: Vec::new(),
            yuv: vec![(
                ALL_OVERLAYS,
                sintonia_core::YuvFormat::new(
                    sintonia_core::YuvLayout::Nv12,
                    sintonia_core::YuvMatrix::Bt709,
                ),
            )],
            verticals: Vec::new(),
            rgba_preview: true,
            rgba_program: true,
        };
        assert!(job.is_passthrough());
        let out = render_cpu(&job);
        assert_eq!(out.index, 7);
        assert!(Arc::ptr_eq(&out.program, &cam));
        assert!(Arc::ptr_eq(&out.preview, &cam));
        // O processador não converte: a saída usa o RGBA.
        assert!(out.yuv.is_empty());
    }

    #[test]
    fn clean_variant_leaves_out_the_layer() {
        let cam = solid([0, 0, 255, 255]);
        let logo = solid([255, 0, 0, 255]);
        let job = FrameJob {
            index: 0,
            preview: Arc::clone(&cam),
            preview_layers: Vec::new(),
            base: BaseJob::Single(Arc::clone(&cam)),
            layers: vec![LayerJob {
                channel: 1,
                frame: logo,
                kind: TransitionKind::Fade,
                level: 1.0,
            }],
            ftb: 0.0,
            variants: vec![0b0001],
            yuv: Vec::new(),
            verticals: Vec::new(),
            rgba_preview: true,
            rgba_program: true,
        };
        assert!(!job.is_passthrough());
        let out = render_cpu(&job);
        assert_eq!(out.program.pixel(0, 0), Some([255, 0, 0, 255]));
        assert_eq!(out.variant(0b0001).pixel(0, 0), Some([0, 0, 255, 255]));
        // Máscara não pedida: o Program inteiro.
        assert!(Arc::ptr_eq(out.variant(0b0100), &out.program));
    }
}
