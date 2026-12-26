//! Mixer na placa de vídeo (ADR 0006, fase 3).
//!
//! O [`GpuCompositor`] desenha cada quadro do mixer: transições, camadas de
//! overlay com efeito, Fade To Black e as versões sem algumas camadas
//! (gravação limpa). As contas são as mesmas, em inteiros, do processador
//! (`sintonia_mixer::compose`), e o resultado sai igual ponto a ponto.
//!
//! - **Nunca espera a placa**: envia o quadro e devolve os que já voltaram (em
//!   geral o anterior). O mixer segura o áudio de cada quadro até o vídeo dele
//!   chegar.
//! - Quadro sem nada para desenhar (uma entrada no ar, sem camadas) nem passa
//!   pela placa: sai na hora, sem cópia.
//! - Quadro de entrada que não mudou não sobe de novo (o título parado, o
//!   logo).
//! - A placa não guarda os quadros das entradas (só lembra quais são): os
//!   buffers das câmeras voltam para elas na hora.
//! - **YUV para as saídas**: as combinações que as saídas pedem em YUV
//!   (`FrameJob::yuv`: NV12 nos encoders, UYVY no NDI e no SDI, v210 no SDI
//!   de 10 bits) saem já convertidas (a conta de `sintonia_core::yuv`), e a
//!   saída não converte RGBA no processador. Com saída pedindo YUV, até o
//!   quadro sem nada para desenhar passa pela placa (só para converter).
//! - **Entradas no YUV de origem** (fase 4): o quadro da entrada pode chegar
//!   como o decodificador ou a câmera entregam (NV12, I420, UYVY, YUY2) e no
//!   tamanho dela; os planos sobem como estão e um passo (`source.wgsl`)
//!   converte e encaixa no quadro do projeto, com tarjas onde sobra. A conta é
//!   a de `sintonia_core::source_yuv`. Preview e Program dessas entradas são
//!   sempre lidos da placa: o processador nunca converte.
//! - **Ajustes de imagem das entradas** (fase 4): quadro com cor, key ou
//!   posição por aplicar ([`VideoFrame::adjusted`]) sobe cru (convertido do
//!   YUV de origem, ou em RGBA) numa imagem à parte, e um passo (`look.wgsl`)
//!   desenha o ajustado no lugar da entrada, com os números de
//!   `sintonia_core::look::draw::LookPlan`.
//! - **Saída vertical 9:16** ([`sintonia_mixer::VerticalJob`]): desenhada aqui
//!   a partir da combinação de camadas dela, com o plano de
//!   `sintonia_mixer::vertical` (mesmo resultado do processador), e entregue
//!   em YUV para os encoders, em RGBA e na prévia pequena da tela. O Program
//!   não volta para a memória por causa dela. Ver [`vertical`].

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use sintonia_core::look::InputLook;
use sintonia_core::look::draw::{Keyer, LookPlan};
use sintonia_core::source_yuv::{Field, SourceLayout, SourceYuv, ToRgb};
use sintonia_core::yuv::YuvPlane;
use sintonia_core::{TransitionKind, VideoFrame, YuvFormat, YuvFrame, YuvLayout};
use sintonia_mixer::compose::ease_in_out;
use sintonia_mixer::{
    ALL_OVERLAYS, BaseJob, Compositor, FrameJob, FrameOutput, LayerJob, VerticalFrame,
};

use crate::blend::GpuContext;
use crate::screen::{GpuScreen, ScreenMonitor};
use crate::{GpuError, GpuResult};

mod vertical;

use vertical::{VerticalGpu, VerticalReads};

/// Quadros na placa ao mesmo tempo. Passou disso, a placa está atrasada e o
/// quadro novo fica de fora (o mixer conta como perdido).
const MAX_IN_FLIGHT: usize = 3;
/// Tempo sem nenhum quadro voltar para considerar que a placa parou (o mixer
/// volta para o processador).
const STALL: Duration = Duration::from_secs(2);
/// Quadros de entrada guardados na placa ao mesmo tempo.
const MAX_INPUTS: usize = 12;
/// Passos de desenho num quadro, no máximo.
const MAX_PASSES: usize = 96;
/// Bytes dos parâmetros de um passo (`Params` no shader).
const PARAMS_SIZE: u64 = 64;
/// Bytes dos parâmetros da conversão de uma entrada (`Params` em `source.wgsl`).
const SOURCE_PARAMS_SIZE: u64 = 96;
/// Tamanho dos parâmetros dos ajustes de imagem (`Params` em `look.wgsl`).
const LOOK_PARAMS_SIZE: u64 = 96;

// Operações do shader (compositor.wgsl).
const OP_FADE: u32 = 1;
const OP_WIPE: u32 = 2;
const OP_SLIDE: u32 = 3;
const OP_ZOOM: u32 = 4;
const OP_LAYER: u32 = 5;
const OP_LAYER_WIPE: u32 = 6;
const OP_LAYER_SLIDE: u32 = 7;
const OP_LAYER_ZOOM: u32 = 8;
const OP_DARKEN: u32 = 9;

// Imagens de trabalho na placa (sempre as mesmas, de quadro em quadro).
const PREVIEW: [usize; 2] = [0, 1];
const BASE: usize = 2;
const CHAIN: [usize; 2] = [3, 4];
const TARGETS: usize = 5;

/// Leitura de um quadro de volta da placa.
const READING: u8 = 0;
const READ_OK: u8 = 1;
const READ_FAILED: u8 = 2;

/// De onde um passo lê.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Src {
    /// Quadro de entrada guardado na placa.
    Input(usize),
    /// Imagem de trabalho.
    Target(usize),
    /// A vertical desenhada, num dos tamanhos ([`vertical`]).
    Vertical(usize),
}

/// Um passo de desenho ou uma leitura de volta.
#[derive(Debug)]
enum Cmd {
    Pass {
        op: u32,
        params: [u32; 7],
        a: Src,
        b: Src,
        dst: usize,
    },
    Read {
        src: Src,
        image: usize,
    },
    /// Copia `src` para a imagem do monitor na tela (dentro da placa).
    Screen {
        src: Src,
        monitor: ScreenMonitor,
    },
    /// Converte `src` para `format` e lê de volta na leitura YUV `image`.
    Yuv {
        src: Src,
        image: usize,
        format: YuvFormat,
    },
    /// Desenha a vertical de `src` na área `stage` ([`vertical`]).
    Vertical {
        src: Src,
        stage: usize,
    },
}

/// Uma imagem pronta de um quadro.
#[derive(Debug)]
enum Image {
    /// Não passou pela placa (é um quadro de entrada).
    Ready(Arc<VideoFrame>),
    /// Vai ser lida da placa (ainda sem área de leitura).
    ToRead,
    /// Voltando da placa.
    Reading(Readback),
    /// Ninguém pediu em RGBA neste quadro (a tela vê direto da placa): sai
    /// o último lido.
    Skipped,
}

#[derive(Debug)]
struct Readback {
    buffer: wgpu::Buffer,
    state: Arc<AtomicU8>,
    /// Tamanho do quadro lido (o do projeto, ou o da vertical).
    size: (u32, u32),
}

/// O plano de um quadro: passos, imagens e quais delas são o Preview, o
/// Program e cada versão sem camadas.
struct Plan {
    cmds: Vec<Cmd>,
    images: Vec<Image>,
    preview: usize,
    program: usize,
    variants: Vec<(u8, usize)>,
    /// Formato e tamanho de cada leitura YUV do quadro.
    yuv: Vec<(YuvFormat, (u32, u32))>,
    /// Cada combinação pedida em YUV e a leitura dela.
    yuv_out: Vec<(u8, usize)>,
    /// As leituras de cada vertical pedida (`None` = não desenhada aqui).
    verticals: Vec<Option<VerticalReads>>,
    /// Quadros que não passaram pela placa e vão para a tela (enviados).
    screen_uploads: Vec<(ScreenMonitor, Arc<VideoFrame>)>,
    /// Monitores cujo quadro não coube na tela (a janela usa o da memória).
    screen_off: Vec<ScreenMonitor>,
}

/// Um quadro enviado à placa.
#[derive(Debug)]
struct InFlight {
    index: u64,
    since: Instant,
    images: Vec<Image>,
    preview: usize,
    program: usize,
    variants: Vec<(u8, usize)>,
    yuv: Vec<(YuvFormat, Readback)>,
    yuv_out: Vec<(u8, usize)>,
    verticals: Vec<Option<VerticalReads>>,
}

/// Quadro de entrada guardado na placa. Lembra qual é sem segurá-lo: o
/// buffer da câmera volta para ela assim que o mixer larga.
#[derive(Debug)]
struct InputSlot {
    frame: Weak<VideoFrame>,
    view: wgpu::TextureView,
    texture: wgpu::Texture,
    used: u64,
    /// Planos do YUV de origem (entrada que chega assim).
    planes: Option<SourcePlanes>,
    /// Quadro cru e tabelas dos ajustes de imagem (entrada que chega assim).
    look: Option<LookStage>,
}

/// Os ajustes de imagem de uma entrada na placa: o quadro cru dela (no
/// tamanho do projeto), a tabela da cor e o grupo do passo.
#[derive(Debug)]
struct LookStage {
    raw: wgpu::Texture,
    raw_view: wgpu::TextureView,
    lut: wgpu::Texture,
    params: wgpu::Buffer,
    group: wgpu::BindGroup,
}

/// Os planos de origem de uma entrada na placa e o grupo da conversão.
#[derive(Debug)]
struct SourcePlanes {
    /// Arranjo e tamanho: mudou, refaz.
    key: (SourceLayout, u32, u32),
    /// Os bytes que estão nos planos: o segundo campo de um quadro
    /// entrelaçado divide os do primeiro e não sobe de novo.
    bytes: Weak<dyn AsRef<[u8]> + Send + Sync>,
    textures: Vec<wgpu::Texture>,
    params: wgpu::Buffer,
    group: wgpu::BindGroup,
}

/// A conversão das entradas no YUV de origem (`source.wgsl`).
struct SourceConvert {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    /// Plano vazio para os lugares que o arranjo não usa.
    empty: wgpu::TextureView,
}

/// O passo dos ajustes de imagem das entradas (`look.wgsl`).
struct LookPass {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

/// Conversão para um arranjo YUV: um passo por plano e uma leitura com os
/// planos um depois do outro.
struct YuvTarget {
    layout: YuvLayout,
    /// Tamanho do quadro (o do projeto, ou o da vertical).
    dims: (u32, u32),
    planes: Vec<YuvPlaneTarget>,
    /// Tamanho da leitura.
    size: u64,
    free: Vec<wgpu::Buffer>,
}

/// Um plano: o passo que o desenha, onde ele fica e onde vai no quadro.
struct YuvPlaneTarget {
    pipeline: wgpu::RenderPipeline,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    extent: wgpu::Extent3d,
    /// Bytes por linha na leitura (alinhados para a cópia).
    row: u32,
    /// Onde começa na leitura.
    offset: u64,
    /// Onde vai no quadro do GStreamer.
    plane: YuvPlane,
}

/// O fundo do Program num quadro.
enum Base {
    /// Um quadro de entrada (sem transição, ou transição na ponta).
    Frame(Arc<VideoFrame>),
    /// A transição desenhada na placa.
    Drawn,
}

/// O mixer na placa de vídeo. Criado por [`GpuContext::into_compositor`] numa
/// thread própria (abrir a placa espera o driver) e entregue ao mixer.
pub struct GpuCompositor {
    ctx: GpuContext,
    width: u32,
    height: u32,
    param_stride: u64,
    params: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    /// Conversões para as saídas (NV12, UYVY e v210) no tamanho do projeto
    /// e no da vertical.
    yuv: Vec<YuvTarget>,
    /// Os passos de cada conversão, compilados ao abrir (o shader não
    /// compila na thread do mixer): cada tamanho novo só cria as imagens.
    yuv_steps: Vec<(YuvLayout, Vec<YuvStep>)>,
    /// A saída vertical 9:16 na placa.
    vertical: VerticalGpu,
    /// Conversão das entradas no YUV de origem.
    source: SourceConvert,
    /// Entradas que subiram em YUV neste quadro: convertem antes dos passos
    /// (no lugar delas, ou na imagem crua quando têm ajustes).
    converts: Vec<(usize, bool)>,
    /// Ajustes de imagem das entradas.
    look: LookPass,
    /// Entradas com ajustes neste quadro: desenhados depois das conversões.
    looks: Vec<usize>,
    zoom_map: wgpu::Texture,
    zoom_view: wgpu::TextureView,
    targets: Vec<(wgpu::Texture, wgpu::TextureView)>,
    inputs: Vec<InputSlot>,
    bind_groups: HashMap<(Src, Src), wgpu::BindGroup>,
    /// Áreas de leitura livres, com o tamanho do quadro de cada uma.
    free_readbacks: Vec<((u32, u32), wgpu::Buffer)>,
    in_flight: VecDeque<InFlight>,
    frame_no: u64,
    /// O Preview e o Output na placa, para a janela (fase 2).
    screen: Arc<GpuScreen>,
    /// O quadro da memória enviado por último a cada monitor da tela (não
    /// manda de novo o mesmo).
    screen_sent: [Weak<VideoFrame>; 2],
    /// O último Preview e o último Program lidos: saem no lugar de um não
    /// lido ([`Image::Skipped`]).
    last_read: [Option<Arc<VideoFrame>>; 2],
    black: Arc<VideoFrame>,
}

impl std::fmt::Debug for GpuCompositor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuCompositor")
            .field("adapter", &self.ctx.adapter().name)
            .field("size", &(self.width, self.height))
            .field("in_flight", &self.in_flight.len())
            .finish_non_exhaustive()
    }
}

impl GpuContext {
    /// O mixer na placa, para quadros `width`×`height`. Fica com a placa
    /// aberta. **Espera o driver** (compila o shader): fora da thread do mixer.
    pub fn into_compositor(self, width: u32, height: u32) -> GpuResult<GpuCompositor> {
        GpuCompositor::new(self, width, height)
    }
}

impl GpuCompositor {
    fn new(ctx: GpuContext, width: u32, height: u32) -> GpuResult<Self> {
        if width == 0 || height == 0 || width.max(height) > ctx.max_texture() {
            return Err(GpuError::TooLarge(width, height, ctx.max_texture()));
        }
        let device = &ctx.device;
        let texture = |label, size: wgpu::Extent3d, format, usage| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            (texture, view)
        };
        let frame = frame_size(width, height);
        let targets = (0..TARGETS)
            .map(|_| {
                texture(
                    "mixer-trabalho",
                    frame,
                    wgpu::TextureFormat::Rgba8Unorm,
                    wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_SRC,
                )
            })
            .collect();
        let (zoom_map, zoom_view) = texture(
            "mixer-zoom",
            wgpu::Extent3d {
                width: width.max(height),
                height: 2 * OVERLAY_ROWS,
                depth_or_array_layers: 1,
            },
            wgpu::TextureFormat::R32Sint,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let align = u64::from(device.limits().min_uniform_buffer_offset_alignment);
        let param_stride = PARAMS_SIZE.next_multiple_of(align.max(1));
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mixer-passos"),
            size: param_stride * MAX_PASSES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let tex_entry = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let float = wgpu::TextureSampleType::Float { filterable: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mixer"),
            entries: &[
                tex_entry(0, float),
                tex_entry(1, float),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(PARAMS_SIZE),
                    },
                    count: None,
                },
                tex_entry(3, wgpu::TextureSampleType::Sint),
            ],
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("compositor.wgsl"));
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mixer"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make_pipeline = |entry: &str, format| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mixer"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = make_pipeline("fs", wgpu::TextureFormat::Rgba8Unorm);
        let source = source_convert(device);
        let look = look_pass(device);
        // Cada plano de cada arranjo: o passo, o formato da imagem e os bytes
        // de cada ponto dela.
        use wgpu::TextureFormat as F;
        type Steps = &'static [(&'static str, F, usize)];
        let specs: [(YuvLayout, Steps); 3] = [
            (
                YuvLayout::Nv12,
                &[("fs_y", F::R8Unorm, 1), ("fs_uv", F::Rg8Unorm, 2)],
            ),
            (YuvLayout::Uyvy, &[("fs_uyvy", F::Rgba8Unorm, 4)]),
            (YuvLayout::V210, &[("fs_v210", F::Rgba32Uint, 16)]),
        ];
        let yuv_steps: Vec<(YuvLayout, Vec<YuvStep>)> = specs
            .into_iter()
            .map(|(layout, steps)| {
                let steps = steps
                    .iter()
                    .map(|&(entry, format, texel)| YuvStep {
                        pipeline: make_pipeline(entry, format),
                        format,
                        texel,
                    })
                    .collect();
                (layout, steps)
            })
            .collect();
        let yuv = yuv_steps
            .iter()
            .map(|(layout, steps)| yuv_target(device, *layout, steps, width, height))
            .collect();
        let vertical = VerticalGpu::new(device);
        ctx.check()?;
        let screen = Arc::new(GpuScreen::new(&ctx.device, width, height));
        Ok(Self {
            ctx,
            width,
            height,
            param_stride,
            params,
            layout,
            pipeline,
            yuv,
            yuv_steps,
            vertical,
            source,
            converts: Vec::new(),
            look,
            looks: Vec::new(),
            zoom_map,
            zoom_view,
            targets,
            inputs: Vec::new(),
            bind_groups: HashMap::new(),
            free_readbacks: Vec::new(),
            in_flight: VecDeque::new(),
            frame_no: 0,
            screen,
            screen_sent: [Weak::new(), Weak::new()],
            last_read: [None, None],
            black: Arc::new(VideoFrame::black(width, height)),
        })
    }

    /// O Preview e o Output na placa, para a janela mostrar direto (só serve
    /// a uma janela que desenha nesta mesma placa).
    pub fn screen(&self) -> Arc<GpuScreen> {
        Arc::clone(&self.screen)
    }

    /// O que está na tela da placa agora, lido de volta. Só para o teste da
    /// placa: **espera**.
    pub(crate) fn screen_frame(&self, monitor: ScreenMonitor) -> GpuResult<VideoFrame> {
        self.screen.read(&self.ctx.queue, monitor)
    }

    /// Espera a placa entregar todos os quadros enviados e devolve-os. Só
    /// para testes e para o teste da placa: **espera**.
    pub fn finish(&mut self) -> GpuResult<Vec<FrameOutput>> {
        let deadline = Instant::now() + STALL;
        let mut out = Vec::new();
        while !self.in_flight.is_empty() {
            self.ctx
                .device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(STALL),
                })
                .map_err(|e| match e {
                    wgpu::PollError::Timeout => GpuError::Timeout,
                    other => GpuError::Rejected(other.to_string()),
                })?;
            self.ctx.check()?;
            let ready = self.collect().map_err(GpuError::Rejected)?;
            if ready.is_empty() && Instant::now() > deadline {
                return Err(GpuError::Timeout);
            }
            out.extend(ready);
        }
        Ok(out)
    }

    /// O quadro cabe na placa (tem o tamanho do projeto; no YUV de origem,
    /// a origem cabe numa imagem da placa).
    fn fits(&self, frame: &VideoFrame) -> bool {
        let max = self.ctx.max_texture();
        let raw = frame.unadjusted();
        (frame.width(), frame.height()) == (self.width, self.height)
            && raw.same_size(frame)
            && raw
                .yuv()
                .is_none_or(|y| y.width() <= max && y.height() <= max)
    }

    /// Põe `frame` na placa (se já não está) e diz onde ficou.
    fn upload(&mut self, frame: &Arc<VideoFrame>) -> Src {
        let now = self.frame_no;
        if let Some(i) = self
            .inputs
            .iter()
            .position(|s| std::ptr::eq(s.frame.as_ptr(), Arc::as_ptr(frame)))
        {
            if let Some(slot) = self.inputs.get_mut(i) {
                slot.used = now;
            }
            return Src::Input(i);
        }
        // Lugar: o que já tem os planos deste quadro (o outro campo do mesmo
        // quadro entrelaçado); senão o de um quadro que já não existe; senão
        // um novo; senão o que está há mais tempo sem uso. Nunca um já usado
        // neste quadro.
        let free = |s: &InputSlot| s.used < now;
        let same_bytes = frame.unadjusted().yuv().and_then(|source| {
            self.inputs.iter().position(|s| {
                free(s)
                    && s.planes
                        .as_ref()
                        .is_some_and(|p| holds_bytes(&p.bytes, source))
            })
        });
        let dead = same_bytes.or_else(|| {
            self.inputs
                .iter()
                .position(|s| free(s) && s.frame.strong_count() == 0)
        });
        let oldest = || {
            self.inputs
                .iter()
                .enumerate()
                .filter(|(_, s)| free(s))
                .min_by_key(|(_, s)| s.used)
                .map(|(i, _)| i)
        };
        let reuse = dead.or_else(|| (self.inputs.len() >= MAX_INPUTS).then(oldest).flatten());
        let index = match reuse {
            Some(i) => i,
            None => {
                let texture = self.ctx.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("mixer-entrada"),
                    size: frame_size(self.width, self.height),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    // Desenhada pela conversão quando a entrada chega em YUV.
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_DST
                        | wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                });
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                self.inputs.push(InputSlot {
                    frame: Weak::new(),
                    view,
                    texture,
                    used: now,
                    planes: None,
                    look: None,
                });
                self.inputs.len() - 1
            }
        };
        // Com ajustes, o cru vai para a imagem à parte e o passo dos ajustes
        // desenha no lugar da entrada.
        let look = frame.look().copied();
        if look.is_some() {
            self.look_stage(index);
        }
        let raw = frame.unadjusted();
        if let Some(source) = raw.yuv() {
            self.upload_source(index, source, look.is_some());
        } else if let Some(slot) = self.inputs.get(index) {
            let texture = match (&look, &slot.look) {
                (Some(_), Some(stage)) => &stage.raw,
                _ => &slot.texture,
            };
            self.ctx.queue.write_texture(
                texture.as_image_copy(),
                raw.data(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.width * 4),
                    rows_per_image: Some(self.height),
                },
                frame_size(self.width, self.height),
            );
        }
        if let Some(look) = look {
            self.upload_look(index, &look);
        }
        if let Some(slot) = self.inputs.get_mut(index) {
            slot.frame = Arc::downgrade(frame);
            slot.used = now;
        }
        Src::Input(index)
    }

    /// Cria (uma vez por lugar) a imagem crua e as tabelas dos ajustes.
    fn look_stage(&mut self, index: usize) {
        if self.inputs.get(index).is_none_or(|s| s.look.is_some()) {
            return;
        }
        let device = &self.ctx.device;
        let raw = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mixer-entrada-crua"),
            size: frame_size(self.width, self.height),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let lut = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mixer-ajuste-cor"),
            size: frame_size(256, 1),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mixer-ajuste"),
            size: LOOK_PARAMS_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let raw_view = raw.create_view(&wgpu::TextureViewDescriptor::default());
        let lut_view = lut.create_view(&wgpu::TextureViewDescriptor::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mixer-ajuste"),
            layout: &self.look.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&raw_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&lut_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: params.as_entire_binding(),
                },
            ],
        });
        if let Some(slot) = self.inputs.get_mut(index) {
            slot.look = Some(LookStage {
                raw,
                raw_view,
                lut,
                params,
                group,
            });
        }
    }

    /// Sobe os números de `look` para o lugar `index` e marca o passo dos
    /// ajustes (depois das conversões).
    fn upload_look(&mut self, index: usize, look: &InputLook) {
        let Some(stage) = self.inputs.get(index).and_then(|s| s.look.as_ref()) else {
            return;
        };
        let plan = LookPlan::new(look, self.width as usize, self.height as usize);
        let lut: Vec<u8> = (0..256)
            .flat_map(|v| {
                let [r, g, b] = plan.colour.lut;
                [r[v], g[v], b[v], 0]
            })
            .collect();
        self.ctx.queue.write_texture(
            stage.lut.as_image_copy(),
            &lut,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256 * 4),
                rows_per_image: Some(1),
            },
            frame_size(256, 1),
        );
        self.ctx
            .queue
            .write_buffer(&stage.params, 0, &look_params(&plan));
        self.looks.push(index);
    }

    /// Sobe os planos de origem de `source` para o lugar `index` e marca a
    /// conversão (feita no começo do quadro, antes dos passos), para a imagem
    /// crua com `into_raw` (a entrada tem ajustes).
    fn upload_source(&mut self, index: usize, source: &SourceYuv, into_raw: bool) {
        let key = (source.layout(), source.width(), source.height());
        let stale = self
            .inputs
            .get(index)
            .is_none_or(|slot| slot.planes.as_ref().is_none_or(|p| p.key != key));
        if stale {
            let planes = self.source_planes(key);
            if let Some(slot) = self.inputs.get_mut(index) {
                slot.planes = Some(planes);
            }
        }
        let Some(planes) = self.inputs.get_mut(index).and_then(|s| s.planes.as_mut()) else {
            return;
        };
        // O outro campo do mesmo quadro: os planos já estão lá, só a conta
        // (o campo à mostra) muda.
        let uploaded = holds_bytes(&planes.bytes, source);
        planes.bytes = Arc::downgrade(source.bytes());
        let planes = &*planes;
        for (i, (texture, plane)) in planes
            .textures
            .iter()
            .zip(source.planes())
            .enumerate()
            .filter(|_| !uploaded)
        {
            let Some((_, rows)) = source
                .layout()
                .plane_size(i, source.width(), source.height())
            else {
                continue;
            };
            let (Some(bytes), Ok(stride), Ok(rows)) = (
                source.data().get(plane.offset..),
                u32::try_from(plane.stride),
                u32::try_from(rows),
            ) else {
                continue;
            };
            self.ctx.queue.write_texture(
                texture.as_image_copy(),
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(rows),
                },
                texture.size(),
            );
        }
        self.ctx
            .queue
            .write_buffer(&planes.params, 0, &source_params(source));
        self.converts.push((index, into_raw));
    }

    /// Imagens dos planos de origem de um arranjo e tamanho, e o grupo da
    /// conversão delas.
    fn source_planes(&self, key: (SourceLayout, u32, u32)) -> SourcePlanes {
        let (layout, w, h) = key;
        let device = &self.ctx.device;
        let (cw, ch) = layout.chroma_size(w, h);
        use wgpu::TextureFormat as F;
        let specs: Vec<(F, u32, u32)> = match layout {
            SourceLayout::Nv12 => vec![(F::R8Uint, w, h), (F::Rg8Uint, cw, ch)],
            SourceLayout::I420 => vec![(F::R8Uint, w, h), (F::R8Uint, cw, ch), (F::R8Uint, cw, ch)],
            SourceLayout::Uyvy | SourceLayout::Yuy2 => vec![(F::Rgba8Uint, cw, h)],
        };
        let textures: Vec<wgpu::Texture> = specs
            .into_iter()
            .map(|(format, width, height)| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("mixer-entrada-yuv"),
                    size: frame_size(width, height),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            })
            .collect();
        let views: Vec<wgpu::TextureView> = textures
            .iter()
            .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()))
            .collect();
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mixer-entrada-yuv"),
            size: SOURCE_PARAMS_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let plane = |i: usize| {
            wgpu::BindingResource::TextureView(views.get(i).unwrap_or(&self.source.empty))
        };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mixer-entrada-yuv"),
            layout: &self.source.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: plane(0),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: plane(1),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: plane(2),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: params.as_entire_binding(),
                },
            ],
        });
        SourcePlanes {
            key,
            bytes: Weak::<Vec<u8>>::new(),
            textures,
            params,
            group,
        }
    }

    fn view(&self, src: Src) -> Option<&wgpu::TextureView> {
        match src {
            Src::Input(i) => self.inputs.get(i).map(|s| &s.view),
            Src::Target(i) => self.targets.get(i).map(|(_, v)| v),
            Src::Vertical(i) => self.vertical.stages.get(i).map(|s| &s.view),
        }
    }

    fn texture(&self, src: Src) -> Option<&wgpu::Texture> {
        match src {
            Src::Input(i) => self.inputs.get(i).map(|s| &s.texture),
            Src::Target(i) => self.targets.get(i).map(|(t, _)| t),
            Src::Vertical(i) => self.vertical.stages.get(i).map(|s| &s.texture),
        }
    }

    /// Tamanho do quadro em `src` (o do projeto, ou o da vertical).
    fn size_of(&self, src: Src) -> (u32, u32) {
        match src {
            Src::Vertical(i) => self
                .vertical
                .stages
                .get(i)
                .map_or((self.width, self.height), |s| (s.width, s.height)),
            Src::Input(_) | Src::Target(_) => (self.width, self.height),
        }
    }

    /// A conversão para `layout` no tamanho `dims` (criada na primeira vez:
    /// só as imagens, os passos já estão compilados).
    fn yuv_for(&mut self, layout: YuvLayout, dims: (u32, u32)) -> Option<&mut YuvTarget> {
        if !self
            .yuv
            .iter()
            .any(|t| t.layout == layout && t.dims == dims)
        {
            let (_, steps) = self.yuv_steps.iter().find(|(l, _)| *l == layout)?;
            let target = yuv_target(&self.ctx.device, layout, steps, dims.0, dims.1);
            self.yuv.push(target);
        }
        self.yuv
            .iter_mut()
            .find(|t| t.layout == layout && t.dims == dims)
    }

    /// Planeja o quadro: os passos na placa e de onde sai cada imagem.
    fn plan(&mut self, job: &FrameJob) -> Plan {
        let mut cmds = Vec::new();
        let mut images = Vec::new();
        let mut zoom_rows = Vec::new();
        // A janela olha a tela na placa: cada monitor vai para a imagem dele.
        let screen = self.screen.watched();
        let mut screen_uploads = Vec::new();
        let mut screen_off = Vec::new();

        // Preview com as camadas só dele (inteiras).
        let tops: Vec<Arc<VideoFrame>> = job
            .preview_layers
            .iter()
            .filter(|f| self.fits(f))
            .cloned()
            .collect();
        let preview = if !self.fits(&job.preview) {
            if screen {
                screen_off.push(ScreenMonitor::Preview);
            }
            push(&mut images, Image::Ready(Arc::clone(&job.preview)))
        } else if tops.is_empty() {
            // Sozinho: sai como está, ou convertido na placa (YUV de origem).
            if job.preview.is_raw() {
                let src = self.upload(&job.preview);
                on_gpu(
                    &mut cmds,
                    &mut images,
                    src,
                    (ScreenMonitor::Preview, screen),
                    job.rgba_preview,
                )
            } else {
                if screen {
                    screen_uploads.push((ScreenMonitor::Preview, Arc::clone(&job.preview)));
                }
                push(&mut images, Image::Ready(Arc::clone(&job.preview)))
            }
        } else {
            let mut cur = self.upload(&job.preview);
            for (n, top) in tops.iter().enumerate() {
                let b = self.upload(top);
                let dst = PREVIEW[n % 2];
                cmds.push(Cmd::Pass {
                    op: OP_LAYER,
                    params: [256, 0, 0, 0, 0, 0, 0],
                    a: cur,
                    b,
                    dst,
                });
                cur = Src::Target(dst);
            }
            on_gpu(
                &mut cmds,
                &mut images,
                cur,
                (ScreenMonitor::Preview, screen),
                job.rgba_preview,
            )
        };

        // Fundo: a entrada, ou a transição (as mesmas decisões de `compose`).
        let base = match &job.base {
            BaseJob::Single(frame) => Base::Frame(Arc::clone(frame)),
            BaseJob::Transition { kind, from, to, t } => {
                let t = *t;
                if !from.same_size(to) || !self.fits(from) {
                    Base::Frame(Arc::clone(if t < 0.5 { from } else { to }))
                } else if t <= 0.0 {
                    Base::Frame(Arc::clone(from))
                } else if t >= 1.0 {
                    Base::Frame(Arc::clone(to))
                } else if let Some((op, params)) = transition_op(*kind, t, self.width, self.height)
                {
                    let a = self.upload(from);
                    let b = self.upload(to);
                    cmds.push(Cmd::Pass {
                        op,
                        params,
                        a,
                        b,
                        dst: BASE,
                    });
                    Base::Drawn
                } else {
                    // Corte: metade de cada.
                    Base::Frame(Arc::clone(if t < 0.5 { from } else { to }))
                }
            }
        };
        let base_fits = match &base {
            Base::Frame(f) => self.fits(f),
            Base::Drawn => true,
        };

        // Program, as versões sem algumas camadas e as pedidas em YUV: cada
        // combinação diferente de camadas é desenhada uma vez.
        let keep = (job.ftb > 0.0).then(|| ((1.0 - job.ftb.clamp(0.0, 1.0)) * 256.0) as u32);
        let mut masks = vec![ALL_OVERLAYS];
        for &m in job
            .variants
            .iter()
            .chain(job.yuv.iter().map(|(m, _)| m))
            .chain(job.verticals.iter().map(|(m, _)| m))
        {
            if !masks.contains(&m) {
                masks.push(m);
            }
        }
        type Layers = Vec<(usize, u32, [u32; 7])>;
        let mut groups: Vec<(Layers, Vec<u8>)> = Vec::new();
        for mask in masks {
            let layers: Layers = job
                .layers
                .iter()
                .enumerate()
                .filter(|(_, l)| mask & (1 << l.channel) != 0 && self.fits(&l.frame))
                .filter_map(|(i, l)| {
                    let (op, params) = layer_op(l, self.width, &mut zoom_rows)?;
                    Some((i, op, params))
                })
                .collect();
            let same = |g: &Layers| g.iter().map(|l| l.0).eq(layers.iter().map(|l| l.0));
            match groups.iter_mut().find(|(g, _)| same(g)) {
                Some((_, ms)) => ms.push(mask),
                None => groups.push((layers, vec![mask])),
            }
        }
        let mut program = 0;
        let mut variants = Vec::new();
        let mut yuv: Vec<(YuvFormat, (u32, u32))> = Vec::new();
        let mut yuv_out = Vec::new();
        let mut verticals: Vec<Option<VerticalReads>> = vec![None; job.verticals.len()];
        for (layers, group) in groups {
            // As verticais desta combinação.
            let here: Vec<usize> = job
                .verticals
                .iter()
                .enumerate()
                .filter(|(_, (m, _))| group.contains(m))
                .map(|(i, _)| i)
                .collect();
            // Os formatos pedidos para esta combinação (cada um uma vez).
            let mut formats: Vec<YuvFormat> = Vec::new();
            for (m, f) in &job.yuv {
                if group.contains(m) && !formats.contains(f) {
                    formats.push(*f);
                }
            }
            let wants_yuv = !formats.is_empty();
            // Onde fica a imagem pronta na placa (`None` = não subiu) e, se
            // não passou pela placa, o próprio quadro.
            let (src, frame) = if !base_fits || (layers.is_empty() && keep.is_none()) {
                match &base {
                    Base::Frame(f) => {
                        // A entrada crua (YUV de origem, ajustes por aplicar)
                        // vira o RGBA pronto na placa (lido de volta); a pronta
                        // sai como está.
                        let source = f.is_raw() && self.fits(f);
                        let src = ((wants_yuv || source || !here.is_empty()) && self.fits(f))
                            .then(|| self.upload(f));
                        (src, (!source).then(|| Arc::clone(f)))
                    }
                    Base::Drawn => (Some(Src::Target(BASE)), None),
                }
            } else {
                let mut cur = match &base {
                    Base::Frame(f) => self.upload(f),
                    Base::Drawn => Src::Target(BASE),
                };
                let mut n = 0;
                for (i, op, params) in &layers {
                    let Some(layer) = job.layers.get(*i) else {
                        continue;
                    };
                    let b = self.upload(&layer.frame);
                    let dst = CHAIN[n % 2];
                    cmds.push(Cmd::Pass {
                        op: *op,
                        params: *params,
                        a: cur,
                        b,
                        dst,
                    });
                    cur = Src::Target(dst);
                    n += 1;
                }
                if let Some(keep) = keep {
                    let dst = CHAIN[n % 2];
                    cmds.push(Cmd::Pass {
                        op: OP_DARKEN,
                        params: [keep, 0, 0, 0, 0, 0, 0],
                        a: cur,
                        b: cur,
                        dst,
                    });
                    cur = Src::Target(dst);
                }
                (Some(cur), None)
            };
            // As verticais saem daqui, logo depois dos passos desta combinação
            // (a próxima reaproveita as imagens de trabalho). A que não dá
            // para desenhar na placa pede o RGBA da combinação: quem pediu
            // desenha no processador.
            let mut fallback = Vec::new();
            for i in here {
                let Some((mask, vjob)) = job.verticals.get(i) else {
                    continue;
                };
                let reads = src.and_then(|src| {
                    self.plan_vertical(&mut cmds, &mut images, &mut yuv, src, vjob)
                });
                if reads.is_none() {
                    fallback.push(*mask);
                }
                if let Some(slot) = verticals.get_mut(i) {
                    *slot = reads;
                }
            }
            let wanted = |m: &u8| job.variants.contains(m) || fallback.contains(m);
            let rgba = group.iter().any(|m| *m == ALL_OVERLAYS || wanted(m));
            // Leituras logo depois dos passos desta combinação. O Program
            // também vai para a tela; em RGBA só se alguém pediu (ou uma
            // gravação limpa igual a ele).
            let program_here = group.contains(&ALL_OVERLAYS);
            let variant_rgba = group.iter().any(wanted);
            let image = match (rgba, frame, src) {
                (false, ..) => None,
                (true, Some(f), _) => {
                    if program_here && screen {
                        if !f.is_raw() && self.fits(&f) {
                            screen_uploads.push((ScreenMonitor::Program, Arc::clone(&f)));
                        } else {
                            screen_off.push(ScreenMonitor::Program);
                        }
                    }
                    Some(push(&mut images, Image::Ready(f)))
                }
                (true, None, Some(src)) if program_here => Some(on_gpu(
                    &mut cmds,
                    &mut images,
                    src,
                    (ScreenMonitor::Program, screen),
                    job.rgba_program || variant_rgba,
                )),
                (true, None, Some(src)) => Some(read(&mut cmds, &mut images, src)),
                (true, None, None) => None,
            };
            let mut converted = Vec::new();
            if let Some(src) = src {
                for format in formats {
                    cmds.push(Cmd::Yuv {
                        src,
                        image: yuv.len(),
                        format,
                    });
                    converted.push((format, yuv.len()));
                    yuv.push((format, (self.width, self.height)));
                }
            }
            for m in group {
                if let Some(image) = image {
                    if m == ALL_OVERLAYS {
                        program = image;
                    } else if wanted(&m) {
                        variants.push((m, image));
                    }
                }
                for (format, i) in &converted {
                    if job.yuv.contains(&(m, *format)) {
                        yuv_out.push((m, *i));
                    }
                }
            }
        }

        // Mapas do zoom das camadas (uma linha de colunas e uma de linhas cada).
        for (row, level) in zoom_rows {
            let t = ease_in_out(level);
            let mut map = zoom_line(self.width, t);
            map.resize(self.width.max(self.height) as usize, -1);
            let mut rows = zoom_line(self.height, t);
            rows.resize(self.width.max(self.height) as usize, -1);
            map.extend(rows);
            let bytes: Vec<u8> = map.iter().flat_map(|v| v.to_le_bytes()).collect();
            self.ctx.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.zoom_map,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: 0, y: row, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                &bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.width.max(self.height) * 4),
                    rows_per_image: Some(2),
                },
                wgpu::Extent3d {
                    width: self.width.max(self.height),
                    height: 2,
                    depth_or_array_layers: 1,
                },
            );
        }
        Plan {
            cmds,
            images,
            preview,
            program,
            variants,
            yuv,
            yuv_out,
            verticals,
            screen_uploads,
            screen_off,
        }
    }

    /// Envia os passos à placa e começa a ler as imagens de volta.
    fn submit(
        &mut self,
        cmds: &[Cmd],
        images: &mut [Image],
        yuv: &[(YuvFormat, Readback)],
    ) -> Result<(), String> {
        // Um lugar de parâmetros por passo (a conversão YUV usa um para todos
        // os planos dela).
        let passes = cmds
            .iter()
            .filter(|c| matches!(c, Cmd::Pass { .. } | Cmd::Yuv { .. }))
            .count();
        if passes > MAX_PASSES {
            return Err(format!("passos demais num quadro ({passes})"));
        }
        // Parâmetros de todos os passos de uma vez.
        let mut bytes = vec![0u8; (self.param_stride * passes.max(1) as u64) as usize];
        let mut n = 0usize;
        for cmd in cmds {
            let words: Vec<u32> = match cmd {
                Cmd::Pass { op, params, .. } => {
                    std::iter::once(*op).chain(params.iter().copied()).collect()
                }
                Cmd::Yuv { format, .. } => std::iter::once(0)
                    .chain(
                        format
                            .matrix
                            .coefficients()
                            .iter()
                            .map(|c| c.cast_unsigned()),
                    )
                    .collect(),
                Cmd::Read { .. } | Cmd::Screen { .. } | Cmd::Vertical { .. } => continue,
            };
            let at = n * self.param_stride as usize;
            for (k, w) in words.iter().enumerate() {
                if let Some(dst) = bytes.get_mut(at + k * 4..at + k * 4 + 4) {
                    dst.copy_from_slice(&w.to_le_bytes());
                }
            }
            n += 1;
        }
        if passes > 0 {
            self.ctx.queue.write_buffer(&self.params, 0, &bytes);
        }
        // Grupos de leitura de cada par de imagens (ficam para os próximos quadros).
        for cmd in cmds {
            let (a, b) = match cmd {
                Cmd::Pass { a, b, .. } => (a, b),
                Cmd::Yuv { src, .. } => (src, src),
                Cmd::Vertical { src, stage } => {
                    // A vertical lê o Program (uma entrada ou uma imagem de
                    // trabalho), nunca outra vertical.
                    let view = match *src {
                        Src::Input(i) => self.inputs.get(i).map(|s| &s.view),
                        Src::Target(i) => self.targets.get(i).map(|(_, v)| v),
                        Src::Vertical(_) => None,
                    }
                    .ok_or_else(|| "vertical sem imagem".to_owned())?;
                    self.vertical.bind(&self.ctx.device, *stage, *src, view)?;
                    continue;
                }
                Cmd::Read { .. } | Cmd::Screen { .. } => continue,
            };
            if !self.bind_groups.contains_key(&(*a, *b)) {
                let (Some(va), Some(vb)) = (self.view(*a), self.view(*b)) else {
                    return Err("imagem de trabalho sumiu".to_owned());
                };
                let group = self
                    .ctx
                    .device
                    .create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("mixer"),
                        layout: &self.layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(va),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(vb),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: &self.params,
                                    offset: 0,
                                    size: wgpu::BufferSize::new(PARAMS_SIZE),
                                }),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: wgpu::BindingResource::TextureView(&self.zoom_view),
                            },
                        ],
                    });
                self.bind_groups.insert((*a, *b), group);
            }
        }

        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("mixer"),
            });
        // Entradas no YUV de origem: viram RGBA antes de qualquer passo (na
        // imagem crua, se têm ajustes).
        for (index, into_raw) in std::mem::take(&mut self.converts) {
            let Some(slot) = self.inputs.get(index) else {
                continue;
            };
            let Some(planes) = &slot.planes else {
                continue;
            };
            let view = match (&slot.look, into_raw) {
                (Some(stage), true) => &stage.raw_view,
                _ => &slot.view,
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mixer-entrada-yuv"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.source.pipeline);
            pass.set_bind_group(0, &planes.group, &[]);
            pass.draw(0..3, 0..1);
        }
        // Ajustes de imagem: do cru para o lugar da entrada.
        for index in std::mem::take(&mut self.looks) {
            let Some(slot) = self.inputs.get(index) else {
                continue;
            };
            let Some(stage) = &slot.look else {
                continue;
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mixer-ajuste"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &slot.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.look.pipeline);
            pass.set_bind_group(0, &stage.group, &[]);
            pass.draw(0..3, 0..1);
        }
        let size = frame_size(self.width, self.height);
        let mut n = 0u64;
        for cmd in cmds {
            match cmd {
                Cmd::Pass { a, b, dst, .. } => {
                    let (Some(group), Some((_, view))) =
                        (self.bind_groups.get(&(*a, *b)), self.targets.get(*dst))
                    else {
                        return Err("imagem de trabalho sumiu".to_owned());
                    };
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("mixer"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    });
                    pass.set_pipeline(&self.pipeline);
                    let offset = u32::try_from(n * self.param_stride)
                        .map_err(|_| "parâmetros grandes demais".to_owned())?;
                    pass.set_bind_group(0, group, &[offset]);
                    pass.draw(0..3, 0..1);
                    n += 1;
                }
                Cmd::Read { src, image } => {
                    let (w, h) = self.size_of(*src);
                    let (Some(texture), Some(Image::Reading(r))) =
                        (self.texture(*src), images.get(*image))
                    else {
                        return Err("leitura sem imagem".to_owned());
                    };
                    encoder.copy_texture_to_buffer(
                        texture.as_image_copy(),
                        wgpu::TexelCopyBufferInfo {
                            buffer: &r.buffer,
                            layout: wgpu::TexelCopyBufferLayout {
                                offset: 0,
                                bytes_per_row: Some(padded_row(w)),
                                rows_per_image: Some(h),
                            },
                        },
                        frame_size(w, h),
                    );
                }
                Cmd::Vertical { src, stage } => {
                    self.vertical.encode(&mut encoder, *stage, *src)?;
                }
                Cmd::Screen { src, monitor } => {
                    let Some(texture) = self.texture(*src) else {
                        return Err("tela sem imagem".to_owned());
                    };
                    encoder.copy_texture_to_texture(
                        texture.as_image_copy(),
                        self.screen.texture(*monitor).as_image_copy(),
                        size,
                    );
                }
                Cmd::Yuv { src, image, format } => {
                    let dims = self.size_of(*src);
                    let (Some(group), Some((_, r)), Some(target)) = (
                        self.bind_groups.get(&(*src, *src)),
                        yuv.get(*image),
                        self.yuv
                            .iter()
                            .find(|t| t.layout == format.layout && t.dims == dims),
                    ) else {
                        return Err("conversão sem imagem".to_owned());
                    };
                    let offset = u32::try_from(n * self.param_stride)
                        .map_err(|_| "parâmetros grandes demais".to_owned())?;
                    for plane in &target.planes {
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("mixer-yuv"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &plane.view,
                                depth_slice: None,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            ..Default::default()
                        });
                        pass.set_pipeline(&plane.pipeline);
                        pass.set_bind_group(0, group, &[offset]);
                        pass.draw(0..3, 0..1);
                    }
                    n += 1;
                    for plane in &target.planes {
                        encoder.copy_texture_to_buffer(
                            plane.texture.as_image_copy(),
                            wgpu::TexelCopyBufferInfo {
                                buffer: &r.buffer,
                                layout: wgpu::TexelCopyBufferLayout {
                                    offset: plane.offset,
                                    bytes_per_row: Some(plane.row),
                                    rows_per_image: Some(plane.extent.height),
                                },
                            },
                            plane.extent,
                        );
                    }
                }
            }
        }
        self.ctx.queue.submit([encoder.finish()]);
        for cmd in cmds {
            if let Cmd::Screen { monitor, .. } = cmd {
                self.screen.wrote(*monitor);
                // A imagem da tela agora é da placa: um quadro da memória
                // depois disso precisa ir de novo.
                if let Some(sent) = self.screen_sent.get_mut(monitor.index()) {
                    *sent = Weak::new();
                }
            }
        }
        let reading = images.iter().filter_map(|image| match image {
            Image::Reading(r) => Some(r),
            _ => None,
        });
        for r in reading.chain(yuv.iter().map(|(_, r)| r)) {
            let state = Arc::clone(&r.state);
            r.buffer.map_async(wgpu::MapMode::Read, .., move |result| {
                let value = if result.is_ok() { READ_OK } else { READ_FAILED };
                state.store(value, Ordering::Release);
            });
        }
        let _ = self.ctx.device.poll(wgpu::PollType::Poll);
        Ok(())
    }

    /// Entrega, em ordem, os quadros que já voltaram da placa.
    fn collect(&mut self) -> Result<Vec<FrameOutput>, String> {
        let mut out = Vec::new();
        while let Some(front) = self.in_flight.front() {
            let mut ready = true;
            let reading = front.images.iter().filter_map(|image| match image {
                Image::Reading(r) => Some(Ok(r)),
                Image::ToRead => Some(Err("quadro sem leitura".to_owned())),
                Image::Ready(_) | Image::Skipped => None,
            });
            for r in reading.chain(front.yuv.iter().map(|(_, r)| Ok(r))) {
                match r?.state.load(Ordering::Acquire) {
                    READING => ready = false,
                    READ_FAILED => return Err("a placa não devolveu o quadro".to_owned()),
                    _ => {}
                }
            }
            if !ready {
                break;
            }
            let Some(frame) = self.in_flight.pop_front() else {
                break;
            };
            let mut frames = Vec::with_capacity(frame.images.len());
            for image in frame.images {
                frames.push(self.finish_image(image)?);
            }
            let mut yuv = Vec::with_capacity(frame.yuv.len());
            for (format, r) in frame.yuv {
                yuv.push(self.finish_yuv(format, r)?);
            }
            let pick = |i: usize| {
                frames
                    .get(i)
                    .cloned()
                    .flatten()
                    .ok_or_else(|| "imagem do quadro faltando".to_owned())
            };
            // Preview e Program não lidos: o último lido (a tela vê da placa).
            let mut monitor = |i: usize, which: usize| -> Result<Arc<VideoFrame>, String> {
                let last = self.last_read.get_mut(which).ok_or("monitor faltando")?;
                match frames.get(i).ok_or("imagem do quadro faltando")? {
                    Some(f) => {
                        *last = Some(Arc::clone(f));
                        Ok(Arc::clone(f))
                    }
                    None => Ok(last.clone().unwrap_or_else(|| Arc::clone(&self.black))),
                }
            };
            let preview = monitor(frame.preview, 0)?;
            let program = monitor(frame.program, 1)?;
            out.push(FrameOutput {
                index: frame.index,
                preview,
                program,
                variants: frame
                    .variants
                    .iter()
                    .map(|(m, i)| Ok((*m, pick(*i)?)))
                    .collect::<Result<_, String>>()?,
                yuv: frame
                    .yuv_out
                    .iter()
                    .map(|(m, i)| {
                        let f = yuv.get(*i).ok_or("YUV do quadro faltando")?;
                        Ok((*m, Arc::clone(f)))
                    })
                    .collect::<Result<_, String>>()?,
                verticals: frame
                    .verticals
                    .iter()
                    .map(|reads| {
                        let Some(reads) = reads else {
                            return Ok(None);
                        };
                        let image = |i: Option<usize>| i.map(pick).transpose();
                        Ok(Some(Arc::new(VerticalFrame {
                            rgba: image(reads.rgba)?,
                            yuv: reads
                                .yuv
                                .iter()
                                .map(|i| yuv.get(*i).cloned().ok_or("YUV da vertical faltando"))
                                .collect::<Result<_, _>>()?,
                            preview: image(reads.preview)?,
                        })))
                    })
                    .collect::<Result<_, String>>()?,
            });
        }
        Ok(out)
    }

    /// Copia a imagem lida da placa para um quadro e devolve a área de
    /// leitura. `None` = não lida (ninguém pediu o RGBA).
    fn finish_image(&mut self, image: Image) -> Result<Option<Arc<VideoFrame>>, String> {
        let r = match image {
            Image::Ready(frame) => return Ok(Some(frame)),
            Image::Skipped => return Ok(None),
            Image::ToRead => return Err("quadro sem leitura".to_owned()),
            Image::Reading(r) => r,
        };
        let (w, h) = r.size;
        let row = w as usize * 4;
        let mut data = Vec::with_capacity(row * h as usize);
        {
            let view = r.buffer.get_mapped_range(..).map_err(|e| e.to_string())?;
            for line in view.chunks(padded_row(w) as usize).take(h as usize) {
                data.extend_from_slice(line.get(..row).unwrap_or(line));
            }
        }
        r.buffer.unmap();
        self.free_readbacks.push((r.size, r.buffer));
        VideoFrame::new(w, h, data)
            .map(|f| Some(Arc::new(f)))
            .map_err(|e| e.to_string())
    }

    /// Manda para a tela os quadros que não passaram pela placa (o mesmo
    /// quadro uma vez só). Diz se mandou algum.
    fn send_to_screen(&mut self, uploads: Vec<(ScreenMonitor, Arc<VideoFrame>)>) -> bool {
        let mut sent = false;
        for (monitor, frame) in uploads {
            let Some(last) = self.screen_sent.get_mut(monitor.index()) else {
                continue;
            };
            if last.upgrade().is_some_and(|l| Arc::ptr_eq(&l, &frame)) {
                continue;
            }
            self.ctx.queue.write_texture(
                self.screen.texture(monitor).as_image_copy(),
                frame.data(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.width * 4),
                    rows_per_image: Some(self.height),
                },
                frame_size(self.width, self.height),
            );
            *last = Arc::downgrade(&frame);
            self.screen.wrote(monitor);
            sent = true;
        }
        sent
    }

    /// Monta o quadro YUV lido da placa (no arranjo do GStreamer) e devolve
    /// a área de leitura.
    fn finish_yuv(&mut self, format: YuvFormat, r: Readback) -> Result<Arc<YuvFrame>, String> {
        let (w, h) = r.size;
        let target = self
            .yuv
            .iter_mut()
            .find(|t| t.layout == format.layout && t.dims == r.size)
            .ok_or("arranjo YUV desconhecido")?;
        let mut data = vec![0u8; format.layout.byte_len(w, h)];
        {
            let view = r.buffer.get_mapped_range(..).map_err(|e| e.to_string())?;
            for p in &target.planes {
                let used = p.plane.row_bytes;
                for line in 0..p.plane.rows {
                    let src = p.offset as usize + line * p.row as usize;
                    let dst = p.plane.offset + line * p.plane.stride;
                    if let (Some(s), Some(d)) =
                        (view.get(src..src + used), data.get_mut(dst..dst + used))
                    {
                        d.copy_from_slice(s);
                    }
                }
            }
        }
        r.buffer.unmap();
        target.free.push(r.buffer);
        YuvFrame::new(w, h, format, data)
            .map(Arc::new)
            .map_err(|e| e.to_string())
    }

    /// Uma área de leitura YUV livre (ou nova) para `layout` num quadro `dims`.
    fn yuv_readback(&mut self, layout: YuvLayout, dims: (u32, u32)) -> Option<Readback> {
        let device = self.ctx.device.clone();
        let target = self.yuv_for(layout, dims)?;
        let buffer = target.free.pop().unwrap_or_else(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mixer-leitura-yuv"),
                size: target.size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        Some(Readback {
            buffer,
            state: Arc::new(AtomicU8::new(READING)),
            size: dims,
        })
    }

    /// Uma área de leitura livre (ou nova) para um quadro `size`.
    fn readback(&mut self, size: (u32, u32)) -> Readback {
        let free = self.free_readbacks.iter().position(|(s, _)| *s == size);
        let buffer = match free {
            Some(i) => self.free_readbacks.swap_remove(i).1,
            None => self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mixer-leitura"),
                size: u64::from(padded_row(size.0)) * u64::from(size.1),
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        };
        Readback {
            buffer,
            state: Arc::new(AtomicU8::new(READING)),
            size,
        }
    }
}

impl Compositor for GpuCompositor {
    fn label(&self) -> String {
        self.ctx.adapter().name.clone()
    }

    fn on_gpu(&self) -> bool {
        true
    }

    fn render(&mut self, job: FrameJob) -> Result<Vec<FrameOutput>, String> {
        self.ctx.check().map_err(|e| e.to_string())?;
        let _ = self.ctx.device.poll(wgpu::PollType::Poll);
        let mut out = self.collect()?;
        if self.in_flight.len() >= MAX_IN_FLIGHT {
            // A placa está atrasada: este quadro fica de fora.
            if self
                .in_flight
                .front()
                .is_some_and(|f| f.since.elapsed() > STALL)
            {
                return Err("a placa de vídeo parou de responder".to_owned());
            }
            return Ok(out);
        }
        self.frame_no += 1;
        let Plan {
            cmds,
            mut images,
            preview,
            program,
            variants,
            yuv,
            yuv_out,
            verticals,
            screen_uploads,
            screen_off,
        } = self.plan(&job);
        for monitor in screen_off {
            self.screen.skip(monitor);
        }
        let sent = self.send_to_screen(screen_uploads);
        let mut readbacks = Vec::with_capacity(yuv.len());
        for (format, dims) in yuv {
            let r = self
                .yuv_readback(format.layout, dims)
                .ok_or("arranjo YUV desconhecido")?;
            readbacks.push((format, r));
        }
        let yuv = readbacks;
        if !cmds.is_empty() {
            for cmd in &cmds {
                if let Cmd::Read { src, image } = cmd
                    && matches!(images.get(*image), Some(Image::ToRead))
                {
                    let r = self.readback(self.size_of(*src));
                    if let Some(slot) = images.get_mut(*image) {
                        *slot = Image::Reading(r);
                    }
                }
            }
            self.submit(&cmds, &mut images, &yuv)?;
        } else if sent {
            // Só envios para a tela: a placa faz assim que recebe algo.
            self.ctx
                .queue
                .submit(std::iter::empty::<wgpu::CommandBuffer>());
        }
        self.in_flight.push_back(InFlight {
            index: job.index,
            since: Instant::now(),
            images,
            preview,
            program,
            variants,
            yuv,
            yuv_out,
            verticals,
        });
        // Quadro que não passou pela placa sai já (se não há outro antes dele).
        out.extend(self.collect()?);
        Ok(out)
    }
}

/// Camadas de overlay (linhas de mapa de zoom: duas por camada).
const OVERLAY_ROWS: u32 = sintonia_core::overlay::OVERLAY_CHANNELS as u32;

/// O passo que converte as entradas no YUV de origem (compilado ao abrir).
fn source_convert(device: &wgpu::Device) -> SourceConvert {
    let plane = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Uint,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("mixer-entrada-yuv"),
        entries: &[
            plane(0),
            plane(1),
            plane(2),
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(SOURCE_PARAMS_SIZE),
                },
                count: None,
            },
        ],
    });
    let shader = device.create_shader_module(wgpu::include_wgsl!("source.wgsl"));
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("mixer-entrada-yuv"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("mixer-entrada-yuv"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    let empty = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mixer-entrada-yuv-vazio"),
        size: frame_size(1, 1),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    SourceConvert {
        pipeline,
        layout,
        empty: empty.create_view(&wgpu::TextureViewDescriptor::default()),
    }
}

/// `bytes` ainda vivos e os mesmos de `source` (então os planos na placa são
/// estes). Vivo garante que o endereço não foi reaproveitado por outro quadro.
fn holds_bytes(bytes: &Weak<dyn AsRef<[u8]> + Send + Sync>, source: &SourceYuv) -> bool {
    bytes
        .upgrade()
        .is_some_and(|b| std::ptr::addr_eq(Arc::as_ptr(&b), Arc::as_ptr(source.bytes())))
}

/// Os parâmetros da conversão de `source` (`Params` em `source.wgsl`).
fn source_params(source: &SourceYuv) -> Vec<u8> {
    let layout = source.layout();
    let code = match layout {
        SourceLayout::Nv12 => 0u32,
        SourceLayout::I420 => 1,
        SourceLayout::Uyvy => 2,
        SourceLayout::Yuy2 => 3,
    };
    let (w, h) = (source.width(), source.height());
    let (cw, ch) = layout.chroma_size(w, h);
    let fit = source.fit();
    let (sx, sy) = source.scale();
    let c = ToRgb::new(source.matrix(), source.range());
    let field = match source.field() {
        None => 0u32,
        Some(Field::Top) => 1,
        Some(Field::Bottom) => 2,
    };
    let words: [u32; 24] = [
        code,
        w,
        h,
        u32::from(layout.half_rows()),
        cw,
        ch,
        field,
        0,
        fit.x,
        fit.y,
        fit.width,
        fit.height,
        sx.to_bits(),
        sy.to_bits(),
        c.y_offset.to_bits(),
        c.y_scale.to_bits(),
        c.c_scale.to_bits(),
        c.cr_r.to_bits(),
        c.cb_g.to_bits(),
        c.cr_g.to_bits(),
        c.cb_b.to_bits(),
        0,
        0,
        0,
    ];
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// O passo dos ajustes de imagem das entradas (compilado ao abrir).
fn look_pass(device: &wgpu::Device) -> LookPass {
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("mixer-ajuste"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(LOOK_PARAMS_SIZE),
                },
                count: None,
            },
        ],
    });
    let shader = device.create_shader_module(wgpu::include_wgsl!("look.wgsl"));
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("mixer-ajuste"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("mixer-ajuste"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    LookPass { pipeline, layout }
}

/// Os parâmetros dos ajustes (`Params` em `look.wgsl`), de um [`LookPlan`].
fn look_params(plan: &LookPlan) -> Vec<u8> {
    let g = &plan.geometry;
    let flags =
        u32::from(g.identity) | (u32::from(g.mirror) << 1) | (u32::from(plan.colour.identity) << 2);
    let (mode, key, key2) = match plan.keyer {
        Keyer::Off => (0u32, [0.0f32; 4], [0.0f32; 4]),
        Keyer::Luma { lo, hi } => (1, [0.0; 4], [lo, hi, 0.0, 0.0]),
        Keyer::Chroma {
            dir,
            mag,
            lo,
            hi,
            spill,
        } => (2, [dir.0, dir.1, mag, spill], [lo, hi, 0.0, 0.0]),
    };
    let size = [
        u32::try_from(g.w).unwrap_or(u32::MAX),
        u32::try_from(g.h).unwrap_or(u32::MAX),
        flags,
        mode,
    ];
    let floats: [f32; 20] = [
        g.crop.0,
        g.crop.1,
        g.crop.2,
        g.crop.3,
        g.center.0,
        g.center.1,
        g.sin,
        g.cos,
        g.inv_zoom,
        plan.opacity,
        plan.colour.saturation,
        0.0,
        key[0],
        key[1],
        key[2],
        key[3],
        key2[0],
        key2[1],
        key2[2],
        key2[3],
    ];
    size.iter()
        .copied()
        .chain(floats.iter().map(|f| f.to_bits()))
        .flat_map(|w| w.to_le_bytes())
        .collect()
}

fn frame_size(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

/// Um plano de uma conversão YUV: o passo, o formato da imagem e os bytes
/// de cada ponto dela.
struct YuvStep {
    pipeline: wgpu::RenderPipeline,
    format: wgpu::TextureFormat,
    texel: usize,
}

/// As imagens da conversão para `layout` de um quadro `width`×`height` (os
/// passos já compilados).
fn yuv_target(
    device: &wgpu::Device,
    layout: YuvLayout,
    steps: &[YuvStep],
    width: u32,
    height: u32,
) -> YuvTarget {
    let mut planes = Vec::new();
    let mut offset = 0u64;
    for (step, plane) in steps.iter().zip(layout.planes(width, height)) {
        let extent = frame_size(
            u32::try_from(plane.row_bytes / step.texel).unwrap_or(u32::MAX),
            u32::try_from(plane.rows).unwrap_or(u32::MAX),
        );
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mixer-yuv"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: step.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let row = u32::try_from(plane.row_bytes)
            .unwrap_or(u32::MAX)
            .next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        planes.push(YuvPlaneTarget {
            pipeline: step.pipeline.clone(),
            texture,
            view,
            extent,
            row,
            offset,
            plane,
        });
        offset += u64::from(row) * u64::from(extent.height);
    }
    YuvTarget {
        layout,
        dims: (width, height),
        planes,
        size: offset,
        free: Vec::new(),
    }
}

/// Bytes por linha de uma leitura `width` pontos de largura (alinhados para a cópia).
fn padded_row(width: u32) -> u32 {
    (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

fn push(images: &mut Vec<Image>, image: Image) -> usize {
    images.push(image);
    images.len() - 1
}

/// Lê `src` de volta (a área de leitura é escolhida antes de enviar).
fn read(cmds: &mut Vec<Cmd>, images: &mut Vec<Image>, src: Src) -> usize {
    let image = push(images, Image::ToRead);
    cmds.push(Cmd::Read { src, image });
    image
}

/// O fim de um monitor desenhado na placa: a cópia para a tela (se a janela
/// olha) e a leitura de volta. Só deixa de ler com a janela mostrando da placa
/// e ninguém mais querendo o RGBA (aí sai o último lido).
fn on_gpu(
    cmds: &mut Vec<Cmd>,
    images: &mut Vec<Image>,
    src: Src,
    (monitor, screen): (ScreenMonitor, bool),
    rgba: bool,
) -> usize {
    if screen {
        cmds.push(Cmd::Screen { src, monitor });
    }
    if rgba || !screen {
        read(cmds, images, src)
    } else {
        push(images, Image::Skipped)
    }
}

/// O passo da transição `kind` no progresso `t` (0 < t < 1), com as bordas
/// calculadas como em `compose`. `None` = corte (não desenha).
fn transition_op(kind: TransitionKind, t: f32, width: u32, height: u32) -> Option<(u32, [u32; 7])> {
    let (w, h) = (width as usize, height as usize);
    let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    match kind {
        TransitionKind::Cut => None,
        TransitionKind::Fade => {
            let weight = (t.clamp(0.0, 1.0) * 256.0) as u16;
            Some((OP_FADE, [u32::from(weight), 0, 0, 0, 0, 0, 0]))
        }
        TransitionKind::Wipe => {
            let t = ease_in_out(t);
            let edge = ((w as f32) * t.clamp(0.0, 1.0)).round() as usize;
            Some((OP_WIPE, [n(edge), 0, 0, 0, 0, 0, 0]))
        }
        TransitionKind::Slide => {
            let t = ease_in_out(t);
            let offset = (((w as f32) * t.clamp(0.0, 1.0)).round() as usize).min(w);
            Some((OP_SLIDE, [n(offset), n(w - offset), 0, 0, 0, 0, 0]))
        }
        TransitionKind::Zoom => {
            let t = ease_in_out(t).clamp(0.0, 1.0);
            let sw = ((w as f32) * t).round().max(1.0) as usize;
            let sh = ((h as f32) * t).round().max(1.0) as usize;
            let x0 = (w - sw.min(w)) / 2;
            let y0 = (h - sh.min(h)) / 2;
            Some((OP_ZOOM, [n(x0), n(y0), n(sw), n(sh), n(w), n(h), 0]))
        }
    }
}

/// O passo da camada `layer` (como `compose::overlay_effect`). `None` = a
/// camada não aparece neste quadro. Zoom anota a linha do mapa e o ponto.
fn layer_op(
    layer: &LayerJob,
    width: u32,
    zoom_rows: &mut Vec<(u32, f32)>,
) -> Option<(u32, [u32; 7])> {
    let level = layer.level;
    let w = width as usize;
    let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    if matches!(layer.kind, TransitionKind::Cut | TransitionKind::Fade) || level >= 1.0 {
        let strength = (level.clamp(0.0, 1.0) * 256.0) as u32;
        return (strength > 0).then_some((OP_LAYER, [strength, 0, 0, 0, 0, 0, 0]));
    }
    if level <= 0.0 {
        return None;
    }
    let t = ease_in_out(level);
    match layer.kind {
        TransitionKind::Wipe => {
            let x1 = ((w as f32 * t).round() as usize).min(w);
            Some((OP_LAYER_WIPE, [n(x1), 0, 0, 0, 0, 0, 0]))
        }
        TransitionKind::Slide => {
            let x0 = ((1.0 - t) * w as f32).round() as usize;
            Some((OP_LAYER_SLIDE, [n(x0), 0, 0, 0, 0, 0, 0]))
        }
        TransitionKind::Zoom => {
            let row = 2 * n(layer.channel);
            if !zoom_rows.iter().any(|(r, _)| *r == row) {
                zoom_rows.push((row, level));
            }
            Some((OP_LAYER_ZOOM, [row, 0, 0, 0, 0, 0, 0]))
        }
        TransitionKind::Cut | TransitionKind::Fade => None,
    }
}

/// De onde vem cada coluna (ou linha) de uma camada crescendo do centro no
/// ponto `t` (já suavizado): −1 = fora. A mesma conta de `overlay_effect`.
fn zoom_line(size: u32, t: f32) -> Vec<i32> {
    let n = size as f32;
    let c = n / 2.0;
    (0..size as usize)
        .map(|i| {
            let v = c + (i as f32 + 0.5 - c) / t;
            if v < 0.0 || v >= n { -1 } else { v as i32 }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GpuSettings, choose, scan};
    use sintonia_core::source_yuv::{Fit, SourcePlane, YuvRange};
    use sintonia_mixer::compositor::render_cpu;

    fn required() -> bool {
        std::env::var_os("SINTONIA_GPU_OBRIGATORIA").is_some_and(|v| v != "0")
    }

    /// Qualquer placa, até a por software; `None` (teste pulado) sem nenhuma.
    fn open(width: u32, height: u32) -> Option<GpuCompositor> {
        let found = scan();
        let index = choose(found.adapters(), &GpuSettings::default())
            .index
            .or_else(|| (!found.adapters().is_empty()).then_some(0));
        let Some(index) = index else {
            assert!(!required(), "nenhuma placa de vídeo (nem por software)");
            eprintln!("sem placa de vídeo: teste pulado");
            return None;
        };
        match found
            .open(index)
            .and_then(|ctx| ctx.into_compositor(width, height))
        {
            Ok(c) => Some(c),
            Err(e) => {
                assert!(!required(), "{e}");
                eprintln!("placa não abriu ({e}): teste pulado");
                None
            }
        }
    }

    /// Quadro com cor e transparência variando ponto a ponto (inclui 0 e 255).
    fn pattern(w: u32, h: u32, seed: u32) -> Arc<VideoFrame> {
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let v = x.wrapping_mul(31 + seed) ^ y.wrapping_mul(17 + seed * 3);
                let alpha = match (x + y + seed) % 5 {
                    0 => 0,
                    1 => 255,
                    _ => v.wrapping_mul(7) % 256,
                };
                data.extend_from_slice(&[
                    (v % 256) as u8,
                    ((v >> 3) % 256) as u8,
                    ((x * 5 + seed * 40) % 256) as u8,
                    alpha as u8,
                ]);
            }
        }
        Arc::new(VideoFrame::new(w, h, data).expect("quadro"))
    }

    fn max_diff(a: &VideoFrame, b: &VideoFrame) -> u8 {
        assert_eq!((a.width(), a.height()), (b.width(), b.height()));
        a.data()
            .iter()
            .zip(b.data())
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0)
    }

    fn job(base: BaseJob, layers: Vec<LayerJob>, ftb: f32, w: u32, h: u32) -> FrameJob {
        FrameJob {
            index: 0,
            preview: pattern(w, h, 9),
            preview_layers: Vec::new(),
            base,
            layers,
            ftb,
            variants: Vec::new(),
            yuv: Vec::new(),
            verticals: Vec::new(),
            rgba_preview: true,
            rgba_program: true,
        }
    }

    // O que as saídas pedem: encoders, NDI/SDI e SDI de 10 bits em 4K.
    const NV12: YuvFormat = YuvFormat {
        layout: YuvLayout::Nv12,
        matrix: sintonia_core::YuvMatrix::Bt709,
    };
    const UYVY: YuvFormat = YuvFormat {
        layout: YuvLayout::Uyvy,
        matrix: sintonia_core::YuvMatrix::Bt601,
    };
    const V210: YuvFormat = YuvFormat {
        layout: YuvLayout::V210,
        matrix: sintonia_core::YuvMatrix::Bt2020,
    };

    /// O Program inteiro nos três formatos.
    fn all_formats() -> Vec<(u8, YuvFormat)> {
        [NV12, UYVY, V210]
            .into_iter()
            .map(|f| (ALL_OVERLAYS, f))
            .collect()
    }

    fn yuv_diff(a: &YuvFrame, b: &YuvFrame) -> u8 {
        assert_eq!((a.width(), a.height()), (b.width(), b.height()));
        assert_eq!(a.format(), b.format());
        assert_eq!(a.data().len(), b.data().len());
        a.data()
            .iter()
            .zip(b.data())
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0)
    }

    /// Desenha cada trabalho na placa e no processador e compara tudo,
    /// inclusive o YUV contra a conversão de referência.
    fn same_as_cpu(gpu: &mut GpuCompositor, jobs: Vec<FrameJob>) {
        let mut expected = Vec::new();
        let mut got = Vec::new();
        for (i, mut job) in jobs.into_iter().enumerate() {
            job.index = i as u64;
            // A referência desenha também as combinações pedidas só em YUV.
            let mut reference = job.clone();
            for (m, _) in &job.yuv {
                if *m != ALL_OVERLAYS && !reference.variants.contains(m) {
                    reference.variants.push(*m);
                }
            }
            let want = render_cpu(&reference);
            let yuv: Vec<(u8, YuvFrame)> = job
                .yuv
                .iter()
                .map(|&(m, f)| (m, YuvFrame::from_rgba(want.variant(m), f)))
                .collect();
            expected.push((want, job.variants.len(), yuv));
            // O que saiu na hora vem no `render`; o resto, esperando. Um de
            // cada vez: com 3 na placa o quadro novo ficaria de fora.
            got.extend(gpu.render(job).expect("placa"));
            got.extend(gpu.finish().expect("placa"));
        }
        assert_eq!(
            got.len(),
            expected.len(),
            "a placa não devolveu todos os quadros"
        );
        for out in got {
            let (want, variants, yuv) = &expected[out.index as usize];
            let what = format!("quadro {}", out.index);
            assert_eq!(max_diff(&out.preview, &want.preview), 0, "{what}: Preview");
            assert_eq!(max_diff(&out.program, &want.program), 0, "{what}: Program");
            assert_eq!(out.variants.len(), *variants, "{what}");
            assert_eq!(out.yuv.len(), yuv.len(), "{what}: YUV");
            for (m, f) in yuv {
                let got = out.yuv(*m, f.format()).expect("YUV");
                let format = f.format().layout;
                assert_eq!(yuv_diff(got, f), 0, "{what}: {format:?} {m:#06b}");
            }
            for (m, f) in want.variants.iter().take(*variants) {
                assert_eq!(
                    max_diff(out.variant(*m), f),
                    0,
                    "{what}: sem camadas {m:#06b}"
                );
            }
        }
    }

    /// Desenha cada vertical na placa e confere ponto a ponto com o
    /// processador: inteira em RGBA, em NV12 e a prévia pequena.
    fn vertical_same_as_cpu(gpu: &mut GpuCompositor, jobs: Vec<FrameJob>) {
        for (i, mut job) in jobs.into_iter().enumerate() {
            job.index = i as u64;
            let reference = render_cpu(&job.for_cpu());
            let out = {
                let mut got = gpu.render(job.clone()).expect("placa");
                got.extend(gpu.finish().expect("placa"));
                got.into_iter()
                    .find(|o| o.index == job.index)
                    .expect("quadro")
            };
            assert_eq!(out.verticals.len(), job.verticals.len(), "quadro {i}");
            for ((mask, v), drawn) in job.verticals.iter().zip(&out.verticals) {
                let what = format!("quadro {i}: {:?} {mask:#06b}", v.look);
                let drawn = drawn.as_ref().expect("a placa desenha a vertical");
                let src = reference.variant(*mask);
                let art = v.art.as_deref();
                let want = sintonia_mixer::vertical::render(src, v.width, v.height, &v.look, art);
                if v.rgba {
                    let got = drawn.rgba.as_ref().expect("vertical em RGBA");
                    assert_eq!(max_diff(got, &want), 0, "{what}: inteira");
                }
                for format in &v.yuv {
                    let got = drawn.yuv(*format).expect("vertical em YUV");
                    let want = YuvFrame::from_rgba(&want, *format);
                    assert_eq!(yuv_diff(got, &want), 0, "{what}: {:?}", format.layout);
                }
                if let Some((w, h)) = v.preview {
                    let want = sintonia_mixer::vertical::render(src, w, h, &v.look, art);
                    let got = drawn.preview.as_ref().expect("prévia da vertical");
                    assert_eq!(max_diff(got, &want), 0, "{what}: prévia");
                }
            }
        }
    }

    #[test]
    fn vertical_matches_the_cpu() {
        use sintonia_core::vertical::{VerticalModel, VerticalPosition, VerticalSettings};
        // Tamanhos ímpares no projeto; a vertical sempre par (NV12).
        let (w, h) = (333, 187);
        let Some(mut gpu) = open(w, h) else {
            return;
        };
        let program = pattern(w, h, 4);
        let logo = pattern(w, h, 6);
        let art = pattern(97, 173, 8);
        let mut looks = Vec::new();
        for model in VerticalModel::ALL {
            for (blur, darken, crop, position) in [
                (70, 30, 50, VerticalPosition::NoMeio),
                (0, 0, 0, VerticalPosition::EmCima),
                (100, 100, 100, VerticalPosition::Embaixo),
                (37, 61, 23, VerticalPosition::NoMeio),
            ] {
                looks.push(VerticalSettings {
                    enabled: true,
                    model,
                    blur,
                    darken,
                    crop_center: crop,
                    position,
                    background_color: [200, 40, 90],
                    ..VerticalSettings::default()
                });
            }
        }
        let mut jobs = Vec::new();
        for (n, look) in looks.into_iter().enumerate() {
            // Com arte e sem; sem camadas (o quadro da entrada sobe só para a
            // vertical) e com uma camada que a vertical não leva.
            let art = (n % 2 == 0).then(|| Arc::clone(&art));
            let layered = n % 3 == 1;
            let layers = if layered {
                vec![LayerJob {
                    channel: 0,
                    frame: Arc::clone(&logo),
                    kind: TransitionKind::Cut,
                    level: 1.0,
                }]
            } else {
                Vec::new()
            };
            let mut j = job(BaseJob::Single(Arc::clone(&program)), layers, 0.0, w, h);
            let vjob = sintonia_mixer::VerticalJob {
                width: 90,
                height: 160,
                look,
                art,
                yuv: vec![NV12],
                rgba: true,
                preview: Some((36, 64)),
            };
            // Com a camada: ora a vertical sem ela (o quadro da entrada), ora
            // com ela (a imagem de trabalho do Program).
            let mask = if layered && n % 2 == 0 {
                0
            } else {
                ALL_OVERLAYS
            };
            j.verticals = vec![(mask, Arc::new(vjob))];
            // Ninguém mais pede o Program: só a vertical sai da placa.
            j.rgba_program = n % 4 == 0;
            jobs.push(j);
        }
        vertical_same_as_cpu(&mut gpu, jobs);
    }

    #[test]
    fn vertical_that_does_not_fit_goes_back_to_the_processor() {
        let (w, h) = (64, 36);
        let Some(mut gpu) = open(w, h) else {
            return;
        };
        // Quadro de outro tamanho: não sobe; a vertical fica para quem pediu,
        // com o RGBA da combinação dela.
        let odd = pattern(w + 2, h, 3);
        let mut j = job(BaseJob::Single(Arc::clone(&odd)), Vec::new(), 0.0, w, h);
        let vjob = sintonia_mixer::VerticalJob {
            width: 18,
            height: 32,
            look: sintonia_core::vertical::VerticalSettings::default(),
            art: None,
            yuv: vec![NV12],
            rgba: false,
            preview: Some((18, 32)),
        };
        j.verticals = vec![(ALL_OVERLAYS, Arc::new(vjob))];
        j.rgba_program = false;
        let mut got = gpu.render(j).expect("placa");
        got.extend(gpu.finish().expect("placa"));
        let out = got.first().expect("quadro");
        assert!(out.verticals.first().is_some_and(Option::is_none));
        assert_eq!(max_diff(&out.program, &odd), 0);
    }

    const KINDS: [TransitionKind; 5] = [
        TransitionKind::Cut,
        TransitionKind::Fade,
        TransitionKind::Wipe,
        TransitionKind::Slide,
        TransitionKind::Zoom,
    ];

    #[test]
    fn every_transition_matches_the_cpu() {
        // Tamanho ímpar: linha que não é múltipla de 256 bytes.
        let (w, h) = (333, 77);
        let Some(mut gpu) = open(w, h) else {
            return;
        };
        let (a, b) = (pattern(w, h, 1), pattern(w, h, 2));
        let mut jobs = Vec::new();
        for kind in KINDS {
            for t in [0.0, 0.01, 0.13, 0.5, 0.77, 0.999, 1.0] {
                let base = BaseJob::Transition {
                    kind,
                    from: Arc::clone(&a),
                    to: Arc::clone(&b),
                    t,
                };
                let mut j = job(base, Vec::new(), 0.0, w, h);
                // Tamanho ímpar também em YUV (bloco na borda, v210 com
                // grupo pela metade).
                j.yuv = all_formats();
                jobs.push(j);
            }
        }
        same_as_cpu(&mut gpu, jobs);
    }

    #[test]
    fn every_layer_effect_and_ftb_match_the_cpu() {
        let (w, h) = (161, 90);
        let Some(mut gpu) = open(w, h) else {
            return;
        };
        let cam = pattern(w, h, 3);
        let logo = pattern(w, h, 4);
        let lower = pattern(w, h, 5);
        let mut jobs = Vec::new();
        for kind in KINDS {
            for level in [0.0, 0.05, 0.3, 0.62, 0.97, 1.0] {
                let layers = vec![
                    LayerJob {
                        channel: 0,
                        frame: Arc::clone(&logo),
                        kind,
                        level,
                    },
                    LayerJob {
                        channel: 2,
                        frame: Arc::clone(&lower),
                        kind: TransitionKind::Zoom,
                        level: 1.0 - level * 0.5,
                    },
                ];
                for ftb in [0.0, 0.35] {
                    let mut j = job(BaseJob::Single(Arc::clone(&cam)), layers.clone(), ftb, w, h);
                    // Gravação limpa: sem a camada 3, sem a 1, sem nenhuma.
                    j.variants = vec![0b0001, 0b0100, 0];
                    // Em YUV: o Program nos três formatos, uma versão limpa e
                    // uma pedida só em YUV (sem a versão RGBA).
                    j.yuv = all_formats();
                    j.yuv.extend([(0b0001, NV12), (0b0010, UYVY)]);
                    jobs.push(j);
                }
            }
        }
        // Camadas por cima de uma transição, e camadas no Preview.
        let mut j = job(
            BaseJob::Transition {
                kind: TransitionKind::Wipe,
                from: Arc::clone(&cam),
                to: Arc::clone(&lower),
                t: 0.4,
            },
            vec![LayerJob {
                channel: 1,
                frame: Arc::clone(&logo),
                kind: TransitionKind::Slide,
                level: 0.5,
            }],
            0.0,
            w,
            h,
        );
        j.preview_layers = vec![Arc::clone(&logo), Arc::clone(&lower)];
        j.variants = vec![0];
        // A mesma, com a versão limpa pedida só em YUV (sai direto da
        // transição, sem leitura RGBA).
        let mut only_yuv = j.clone();
        only_yuv.variants.clear();
        only_yuv.yuv = vec![(ALL_OVERLAYS, V210), (0, UYVY), (0, NV12)];
        jobs.push(j);
        jobs.push(only_yuv);
        same_as_cpu(&mut gpu, jobs);
    }

    #[test]
    fn nothing_to_draw_comes_back_at_once_without_copying() {
        let (w, h) = (64, 36);
        let Some(mut gpu) = open(w, h) else {
            return;
        };
        let cam = pattern(w, h, 6);
        // Camada de outro tamanho não aparece (como no processador).
        let odd = pattern(10, 10, 7);
        let mut j = job(
            BaseJob::Single(Arc::clone(&cam)),
            vec![LayerJob {
                channel: 0,
                frame: odd,
                kind: TransitionKind::Fade,
                level: 1.0,
            }],
            0.0,
            w,
            h,
        );
        j.index = 41;
        let out = gpu.render(j).expect("placa");
        assert_eq!(out.len(), 1, "sem nada para desenhar, sai no mesmo quadro");
        assert!(Arc::ptr_eq(&out[0].program, &cam));
        assert_eq!(out[0].index, 41);
    }

    /// A imagem do monitor na tela da placa, num quadro.
    fn on_screen(gpu: &GpuCompositor, monitor: ScreenMonitor) -> VideoFrame {
        gpu.screen_frame(monitor).expect("tela")
    }

    #[test]
    fn screen_shows_preview_and_output_without_reading_them_back() {
        let (w, h) = (96, 54);
        let Some(mut gpu) = open(w, h) else {
            return;
        };
        let screen = gpu.screen();
        let (a, b, logo) = (pattern(w, h, 1), pattern(w, h, 2), pattern(w, h, 3));
        let make = |rgba: bool, variants: Vec<u8>| {
            let mut j = job(
                BaseJob::Transition {
                    kind: TransitionKind::Fade,
                    from: Arc::clone(&a),
                    to: Arc::clone(&b),
                    t: 0.4,
                },
                vec![LayerJob {
                    channel: 0,
                    frame: Arc::clone(&logo),
                    kind: TransitionKind::Fade,
                    level: 1.0,
                }],
                0.2,
                w,
                h,
            );
            j.preview_layers = vec![Arc::clone(&logo)];
            j.variants = variants;
            j.rgba_preview = rgba;
            j.rgba_program = rgba;
            j
        };

        // A janela não olha: nada vai para a tela (lido, outro quadro).
        let mut other = make(true, Vec::new());
        other.ftb = 0.7;
        gpu.render(other).expect("placa");
        gpu.finish().expect("placa");
        assert_eq!(screen.frames(ScreenMonitor::Program), 0);
        assert!(!screen.shows(ScreenMonitor::Program));

        // Olhando, sem ninguém querer o RGBA: a tela tem o quadro e nada
        // volta (sai o último lido).
        screen.watch();
        let quiet = make(false, Vec::new());
        let want = render_cpu(&quiet);
        let mut out = gpu.render(quiet).expect("placa");
        out.extend(gpu.finish().expect("placa"));
        let read_before = out.last().expect("quadro").program.clone();
        assert!(screen.shows(ScreenMonitor::Preview));
        assert!(screen.shows(ScreenMonitor::Program));
        assert_eq!(
            max_diff(&on_screen(&gpu, ScreenMonitor::Program), &want.program),
            0
        );
        assert_eq!(
            max_diff(&on_screen(&gpu, ScreenMonitor::Preview), &want.preview),
            0
        );
        assert!(
            max_diff(&read_before, &want.program) > 0,
            "não pedido: o Program não deveria ter sido lido"
        );

        // Pedido: lido como sempre, e o próximo não pedido repete esse.
        let asked = make(true, Vec::new());
        let want = render_cpu(&asked);
        let mut out = gpu.render(asked).expect("placa");
        out.extend(gpu.finish().expect("placa"));
        let read = out.last().expect("quadro").program.clone();
        assert_eq!(max_diff(&read, &want.program), 0);
        let mut out = gpu.render(make(false, Vec::new())).expect("placa");
        out.extend(gpu.finish().expect("placa"));
        assert!(Arc::ptr_eq(&out.last().expect("quadro").program, &read));

        // Gravação limpa com as mesmas camadas do Program: lida mesmo sem
        // ninguém querer o Program.
        let clean = make(false, vec![0b0001]);
        let want = render_cpu(&clean);
        let mut out = gpu.render(clean).expect("placa");
        out.extend(gpu.finish().expect("placa"));
        let last = out.last().expect("quadro");
        assert_eq!(max_diff(last.variant(0b0001), want.variant(0b0001)), 0);

        // Nada a desenhar: o quadro da entrada vai para a tela uma vez só.
        let cam = pattern(w, h, 6);
        let mut single = job(BaseJob::Single(Arc::clone(&cam)), Vec::new(), 0.0, w, h);
        single.preview = Arc::clone(&cam);
        single.rgba_preview = false;
        single.rgba_program = false;
        let frames = screen.frames(ScreenMonitor::Program);
        let out = gpu.render(single.clone()).expect("placa");
        assert!(
            Arc::ptr_eq(&out[0].program, &cam),
            "quadro da entrada sai na hora"
        );
        assert_eq!(screen.frames(ScreenMonitor::Program), frames + 1);
        gpu.render(single).expect("placa");
        assert_eq!(screen.frames(ScreenMonitor::Program), frames + 1);
        assert_eq!(max_diff(&on_screen(&gpu, ScreenMonitor::Program), &cam), 0);
        assert_eq!(max_diff(&on_screen(&gpu, ScreenMonitor::Preview), &cam), 0);

        // Quadro de outro tamanho: a tela avisa que não tem (a janela usa o
        // da memória, que vem sempre nesse caso).
        let odd = pattern(w / 2, h, 8);
        let mut wrong = job(BaseJob::Single(Arc::clone(&odd)), Vec::new(), 0.0, w, h);
        wrong.rgba_program = false;
        let out = gpu.render(wrong).expect("placa");
        assert!(Arc::ptr_eq(&out[0].program, &odd));
        assert!(!screen.shows(ScreenMonitor::Program));
        assert!(screen.shows(ScreenMonitor::Preview));
    }

    /// Entrada no YUV de origem `layout`, `size` (pixels `par`) num quadro
    /// `canvas`, com bytes variando ponto a ponto e sobra no fim das linhas.
    fn source_frame(
        layout: SourceLayout,
        (w, h): (u32, u32),
        canvas: (u32, u32),
        par: (u32, u32),
        (matrix, range): (sintonia_core::YuvMatrix, YuvRange),
        seed: u32,
    ) -> Arc<VideoFrame> {
        let mut data = Vec::new();
        let mut planes = Vec::new();
        for i in 0..layout.planes() {
            let (row, rows) = layout.plane_size(i, w, h).expect("plano");
            let stride = row.next_multiple_of(8) + 8;
            planes.push(SourcePlane {
                offset: data.len(),
                stride,
            });
            for y in 0..rows {
                for x in 0..stride {
                    let v = (x as u32).wrapping_mul(37 + seed)
                        ^ (y as u32).wrapping_mul(11 + i as u32 * 5 + seed);
                    data.push(if x < row { (v % 256) as u8 } else { 0xEE });
                }
            }
        }
        let bytes: sintonia_core::frame::SharedBytes = Arc::new(data);
        let source = SourceYuv::new(
            layout,
            (w, h),
            matrix,
            range,
            planes,
            bytes,
            canvas,
            Fit::inside(w, h, par, canvas),
        )
        .expect("quadro de origem");
        Arc::new(VideoFrame::from_yuv(source))
    }

    /// A referência do processador, num quadro à parte (não mexe no `frame`).
    fn cpu_rgba(frame: &VideoFrame) -> VideoFrame {
        let source = frame.yuv().expect("YUV de origem");
        let (w, h) = source.canvas();
        VideoFrame::new(w, h, source.to_rgba()).expect("quadro")
    }

    const ORIGINS: [SourceLayout; 4] = [
        SourceLayout::Nv12,
        SourceLayout::I420,
        SourceLayout::Uyvy,
        SourceLayout::Yuy2,
    ];

    const COLOURS: [(sintonia_core::YuvMatrix, YuvRange); 3] = [
        (sintonia_core::YuvMatrix::Bt709, YuvRange::Limited),
        (sintonia_core::YuvMatrix::Bt601, YuvRange::Full),
        (sintonia_core::YuvMatrix::Bt2020, YuvRange::Limited),
    ];

    #[test]
    fn source_yuv_inputs_convert_and_scale_like_the_cpu() {
        let (w, h) = (64, 36);
        let Some(mut gpu) = open(w, h) else {
            return;
        };
        // Mesmo tamanho, menor, maior, 4:3 (tarjas), ímpar, pixel não
        // quadrado e bem mais largo (tarjas em cima e embaixo).
        let cases = [
            ((64, 36), (1, 1)),
            ((32, 18), (1, 1)),
            ((128, 72), (1, 1)),
            ((48, 36), (1, 1)),
            ((33, 19), (1, 1)),
            ((40, 30), (10, 11)),
            ((150, 37), (1, 1)),
        ];
        let mut index = 0;
        for layout in ORIGINS {
            for (k, &(size, par)) in cases.iter().enumerate() {
                let colour = COLOURS[k % COLOURS.len()];
                let cam = source_frame(layout, size, (w, h), par, colour, k as u32);
                let mut job = job(BaseJob::Single(Arc::clone(&cam)), Vec::new(), 0.0, w, h);
                job.preview = Arc::clone(&cam);
                job.index = index;
                index += 1;
                let mut out = gpu.render(job).expect("desenhar");
                out.extend(gpu.finish().expect("terminar"));
                let got = out.pop().expect("quadro");
                assert!(
                    !cam.converted_on_cpu(),
                    "{layout:?} {size:?}: o processador converteu"
                );
                let want = cpu_rgba(&cam);
                let d = max_diff(&got.program, &want);
                assert!(d <= 1, "{layout:?} {size:?} {colour:?}: Program difere {d}");
                let d = max_diff(&got.preview, &want);
                assert!(d <= 1, "{layout:?} {size:?}: Preview difere {d}");
            }
        }
    }

    #[test]
    fn interlaced_inputs_show_each_field_like_the_cpu() {
        let (w, h) = (64, 36);
        let Some(mut gpu) = open(w, h) else {
            return;
        };
        let mut index = 0;
        for layout in ORIGINS {
            // 1080i encolhido e do tamanho do projeto (com a cor do 4:2:0
            // também em campos).
            for (k, size) in [(64, 36), (96, 54), (40, 30)].into_iter().enumerate() {
                let woven = source_frame(layout, size, (w, h), (1, 1), COLOURS[k], 7 + k as u32);
                let source = woven.yuv().expect("YUV").clone();
                let mut shown = Vec::new();
                for field in [Field::Top, Field::Bottom] {
                    // O segundo campo divide os bytes do primeiro, que segue vivo.
                    let cam =
                        Arc::new(VideoFrame::from_yuv(source.clone().with_field(Some(field))));
                    let mut job = job(BaseJob::Single(Arc::clone(&cam)), Vec::new(), 0.0, w, h);
                    job.preview = Arc::clone(&cam);
                    job.index = index;
                    index += 1;
                    let mut out = gpu.render(job).expect("desenhar");
                    out.extend(gpu.finish().expect("terminar"));
                    let got = out.pop().expect("quadro");
                    assert!(!cam.converted_on_cpu(), "{layout:?} {size:?} {field:?}");
                    let want = cpu_rgba(&cam);
                    let d = max_diff(&got.program, &want);
                    assert!(d <= 1, "{layout:?} {size:?} {field:?}: Program difere {d}");
                    let d = max_diff(&got.preview, &want);
                    assert!(d <= 1, "{layout:?} {size:?} {field:?}: Preview difere {d}");
                    shown.push((cam, want));
                }
                // Os dois campos mostram imagens diferentes (o padrão muda de
                // linha para linha).
                assert!(
                    max_diff(&shown[0].1, &shown[1].1) > 1,
                    "{layout:?} {size:?}: os campos saíram iguais"
                );
            }
        }
    }

    #[test]
    fn source_yuv_inputs_mix_like_the_cpu() {
        let (w, h) = (64, 36);
        let Some(mut gpu) = open(w, h) else {
            return;
        };
        let cam = || source_frame(SourceLayout::Nv12, (128, 72), (w, h), (1, 1), COLOURS[0], 1);
        let usb = || source_frame(SourceLayout::Yuy2, (48, 36), (w, h), (1, 1), COLOURS[1], 2);
        let mut jobs = Vec::new();
        for kind in [
            TransitionKind::Fade,
            TransitionKind::Wipe,
            TransitionKind::Slide,
            TransitionKind::Zoom,
        ] {
            jobs.push(job(
                BaseJob::Transition {
                    kind,
                    from: cam(),
                    to: pattern(w, h, 3),
                    t: 0.4,
                },
                Vec::new(),
                0.0,
                w,
                h,
            ));
        }
        // Câmera USB numa camada por cima da outra, com FTB pela metade.
        jobs.push(job(
            BaseJob::Single(cam()),
            vec![LayerJob {
                channel: 1,
                frame: usb(),
                kind: TransitionKind::Fade,
                level: 0.6,
            }],
            0.5,
            w,
            h,
        ));
        for (i, mut job) in jobs.into_iter().enumerate() {
            job.index = i as u64;
            let mut out = gpu.render(job.clone()).expect("desenhar");
            out.extend(gpu.finish().expect("terminar"));
            let got = out.pop().expect("quadro");
            // A referência converte no processador (a mesma conta).
            let want = render_cpu(&job);
            let d = max_diff(&got.program, &want.program);
            assert!(d <= 2, "quadro {i}: Program difere {d}");
        }
    }

    /// Diferença entre dois quadros com transparência, como aparece: alfa e
    /// cor multiplicada pelo alfa (onde quase some, a cor não importa).
    /// Devolve a maior e quantos pontos passam de `limit`.
    fn shown_diff(a: &VideoFrame, b: &VideoFrame, limit: u32) -> (u32, usize) {
        assert_eq!((a.width(), a.height()), (b.width(), b.height()));
        let mut worst = 0;
        let mut over = 0;
        for (p, q) in a.data().chunks_exact(4).zip(b.data().chunks_exact(4)) {
            let (pa, qa) = (u32::from(p[3]), u32::from(q[3]));
            let mut d = pa.abs_diff(qa);
            for c in 0..3 {
                let x = u32::from(p[c]) * pa;
                let y = u32::from(q[c]) * qa;
                d = d.max(x.abs_diff(y).div_ceil(255));
            }
            worst = worst.max(d);
            over += usize::from(d > limit);
        }
        (worst, over)
    }

    /// Os ajustes de imagem que a placa aplica: um de cada tipo e todos juntos.
    fn looks() -> Vec<(&'static str, InputLook)> {
        use sintonia_core::look::{KeyMode, Position};
        let mut out = Vec::new();
        let mut l = InputLook::default();
        l.colour.brightness = 0.15;
        l.colour.contrast = 1.3;
        l.colour.gamma = 1.4;
        l.colour.saturation = 1.6;
        l.colour.red = 0.8;
        out.push(("cor", l));
        let mut l = InputLook::default();
        l.colour.saturation = 0.0;
        l.colour.blue = 1.5;
        l.colour.opacity = 0.6;
        out.push(("preto e branco", l));
        let mut l = InputLook::default();
        l.key.mode = KeyMode::Chroma;
        l.key.color = [20, 190, 40];
        l.key.spill = 0.6;
        out.push(("chroma", l));
        let mut l = InputLook::default();
        l.key.mode = KeyMode::Luma;
        l.key.luma_threshold = 0.3;
        l.key.luma_softness = 0.15;
        out.push(("luma", l));
        let mut l = InputLook::default();
        l.position.zoom = 1.3;
        l.position.pan_x = 0.1;
        l.position.pan_y = -0.05;
        out.push(("zoom", l));
        let mut l = InputLook::default();
        l.position.rotate = 17.0;
        l.position.crop = [0.1, 0.05, 0.08, 0.12];
        l.position.mirror = true;
        out.push(("girar", l));
        let mut l = InputLook::default();
        l.position.mirror = true;
        l.position.crop = [0.2, 0.0, 0.0, 0.25];
        out.push(("espelhar", l));
        out.push((
            "canto",
            InputLook {
                position: Position::picture_in_picture(3),
                ..InputLook::default()
            },
        ));
        let mut l = out[0].1;
        l.key = out[2].1.key;
        l.position.zoom = 0.7;
        l.position.rotate = -30.0;
        l.colour.opacity = 0.8;
        out.push(("tudo", l));
        out
    }

    /// Fundo verde com uma figura no meio (para o chroma key).
    fn green_screen(w: u32, h: u32) -> Arc<VideoFrame> {
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let inside = x > w / 4 && x < w * 3 / 4 && y > h / 5 && y < h * 4 / 5;
                let px = if inside {
                    [(x * 7 % 256) as u8, (90 + y * 3 % 120) as u8, 200, 255]
                } else {
                    [20 + (x % 7) as u8, 180 + (y % 20) as u8, 35, 255]
                };
                data.extend_from_slice(&px);
            }
        }
        Arc::new(VideoFrame::new(w, h, data).expect("quadro"))
    }

    #[test]
    fn input_looks_match_the_cpu() {
        let (w, h) = (96, 54);
        let Some(mut gpu) = open(w, h) else {
            return;
        };
        // Novos a cada ajuste: a referência do processador converte o YUV.
        let raws = || -> Vec<(&str, Arc<VideoFrame>)> {
            vec![
                ("RGBA", pattern(w, h, 4)),
                ("verde", green_screen(w, h)),
                (
                    "NV12",
                    source_frame(
                        SourceLayout::Nv12,
                        (192, 108),
                        (w, h),
                        (1, 1),
                        COLOURS[0],
                        3,
                    ),
                ),
                (
                    "UYVY 4:3",
                    source_frame(SourceLayout::Uyvy, (72, 54), (w, h), (1, 1), COLOURS[1], 5),
                ),
            ]
        };
        let mut index = 0;
        for (name, look) in looks() {
            for (origin, raw) in &raws() {
                let adjusted = VideoFrame::adjusted(Arc::clone(raw), look);
                // Sozinho no ar e no Preview; e numa camada por cima de outra.
                let alone = {
                    let mut j = job(
                        BaseJob::Single(Arc::clone(&adjusted)),
                        Vec::new(),
                        0.0,
                        w,
                        h,
                    );
                    j.preview = Arc::clone(&adjusted);
                    j
                };
                let layered = job(
                    BaseJob::Single(pattern(w, h, 8)),
                    vec![LayerJob {
                        channel: 2,
                        frame: Arc::clone(&adjusted),
                        kind: TransitionKind::Fade,
                        level: 1.0,
                    }],
                    0.0,
                    w,
                    h,
                );
                let mut got = Vec::new();
                for mut j in [alone.clone(), layered.clone()] {
                    j.index = index;
                    index += 1;
                    let mut out = gpu.render(j).expect("desenhar");
                    out.extend(gpu.finish().expect("terminar"));
                    got.push(out.pop().expect("quadro"));
                }
                assert!(
                    !adjusted.converted_on_cpu(),
                    "{name}/{origin}: o processador ajustou"
                );
                for out in &got {
                    assert!(
                        !Arc::ptr_eq(&out.program, &adjusted)
                            && !Arc::ptr_eq(&out.preview, &adjusted),
                        "{name}/{origin}: não passou pela placa"
                    );
                }
                // A referência: o processador desenhando os mesmos trabalhos.
                let want_alone = render_cpu(&alone);
                let want_layered = render_cpu(&layered);
                assert_ne!(
                    want_alone.program.data(),
                    raw.data(),
                    "{name}/{origin}: o ajuste não mudou nada"
                );
                // Igual ponto a ponto no Mesa; outra placa pode arredondar
                // diferente (até 2) e, bem na borda de um recorte girado,
                // deixar um ponto dentro ou fora.
                let few = (w * h / 500) as usize;
                for (what, g, e) in [
                    ("Program", &got[0].program, &want_alone.program),
                    ("Preview", &got[0].preview, &want_alone.preview),
                    ("camada", &got[1].program, &want_layered.program),
                ] {
                    let (worst, over) = shown_diff(g, e, 2);
                    assert!(
                        over <= few,
                        "{name}/{origin} {what}: {over} pontos diferem mais que 2 (maior {worst})"
                    );
                }
            }
        }
    }

    #[test]
    fn camera_alone_on_air_is_also_converted_to_yuv() {
        let (w, h) = (98, 55);
        let Some(mut gpu) = open(w, h) else {
            return;
        };
        let cam = pattern(w, h, 11);
        let mut j = job(BaseJob::Single(Arc::clone(&cam)), Vec::new(), 0.0, w, h);
        j.yuv = all_formats();
        let mut out = gpu.render(j).expect("placa");
        out.extend(gpu.finish().expect("placa"));
        assert_eq!(out.len(), 1);
        // O RGBA continua sendo o da câmera (sem leitura); só o YUV veio da placa.
        assert!(Arc::ptr_eq(&out[0].program, &cam));
        for format in [NV12, UYVY, V210] {
            let want = YuvFrame::from_rgba(&cam, format);
            let got = out[0].yuv(ALL_OVERLAYS, format).expect("YUV");
            assert_eq!(yuv_diff(got, &want), 0, "{format:?}");
        }
        // Sem saída pedindo YUV, o mesmo quadro nem passa pela placa.
        let j = job(BaseJob::Single(Arc::clone(&cam)), Vec::new(), 0.0, w, h);
        let out = gpu.render(j).expect("placa");
        assert_eq!(out.len(), 1);
        assert!(out[0].yuv.is_empty());
    }

    #[test]
    fn camera_frames_are_not_held_by_the_gpu() {
        let (w, h) = (64, 36);
        let Some(mut gpu) = open(w, h) else {
            return;
        };
        let logo = pattern(w, h, 8);
        let mut delivered = 0;
        for i in 0..20 {
            // Cada quadro da câmera é novo; só o logo se repete.
            let cam = pattern(w, h, i);
            let weak = Arc::downgrade(&cam);
            let mut j = job(
                BaseJob::Single(cam),
                vec![LayerJob {
                    channel: 0,
                    frame: Arc::clone(&logo),
                    kind: TransitionKind::Fade,
                    level: 1.0,
                }],
                0.0,
                w,
                h,
            );
            j.index = i.into();
            j.preview = Arc::clone(&logo);
            delivered += gpu.render(j).expect("placa").len();
            assert!(
                weak.upgrade().is_none(),
                "a placa segurou o quadro da câmera"
            );
        }
        delivered += gpu.finish().expect("placa").len();
        // Até 3 na placa ao mesmo tempo; o resto pode ter ficado de fora.
        assert!(delivered >= 3, "{delivered} quadros entregues");
        // Lugares na placa: o logo e as câmeras que vão sendo trocadas.
        assert!(gpu.inputs.len() <= 3, "{} lugares", gpu.inputs.len());
    }

    #[test]
    fn mixer_runs_on_the_gpu_during_a_transition() {
        use parking_lot::Mutex;
        use sintonia_core::{InputId, TransitionConfig, VideoFormat};
        use sintonia_mixer::{Mixer, ProgramSink, ProgramTick, SourceHandle};

        struct Collect(Mutex<Vec<ProgramTick>>, Option<YuvFormat>);
        impl ProgramSink for Collect {
            fn push(&self, tick: &ProgramTick) {
                self.0.lock().push(tick.clone());
            }

            fn wants_yuv(&self) -> Option<YuvFormat> {
                self.1
            }
        }
        let format = VideoFormat::new(96, 54, 30, 1);
        let Some(gpu) = open(format.width, format.height) else {
            return;
        };
        let m = Mixer::start(format).expect("mixer");
        let (a, b) = (InputId::from_raw(1), InputId::from_raw(2));
        for (id, seed) in [(a, 1), (b, 2)] {
            let src = SourceHandle::new();
            src.video
                .publish(pattern(format.width, format.height, seed));
            src.audio.lock().push(&vec![0.25; 96_000]);
            m.add_source(id, src);
        }
        m.set_preview(Some(a));
        m.cut();
        m.set_preview(Some(b));
        m.set_compositor(Some(Box::new(gpu)));
        let sink = Arc::new(Collect(Mutex::new(Vec::new()), None));
        let encoder = Arc::new(Collect(Mutex::new(Vec::new()), Some(NV12)));
        let sdi = Arc::new(Collect(Mutex::new(Vec::new()), Some(V210)));
        let id = m.add_sink(sink.clone());
        let enc_id = m.add_sink(encoder.clone());
        let sdi_id = m.add_sink(sdi.clone());
        let wait = |cond: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(10);
            while !cond() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
            cond()
        };
        assert!(wait(&|| m.compositor().on_gpu), "{:?}", m.compositor());
        m.transition(TransitionConfig::new(TransitionKind::Fade, 500));
        assert!(wait(&|| m.program() == Some(b)), "a transição não terminou");
        assert!(wait(&|| sink.0.lock().len() >= 20));
        m.remove_sink(id);
        m.remove_sink(enc_id);
        m.remove_sink(sdi_id);
        // O encoder (NV12) e o SDI (v210) receberam cada quadro também no
        // formato deles, igual à conversão de referência do RGBA do mesmo
        // quadro (inclusive no meio do Fade).
        for out in [&encoder, &sdi] {
            let got = out.0.lock();
            assert!(got.len() >= 20);
            let format = out.1.expect("formato");
            for t in got.iter() {
                let yuv = t.yuv.as_ref().expect("YUV da placa");
                assert_eq!(yuv_diff(yuv, &YuvFrame::from_rgba(&t.video, format)), 0);
            }
        }
        assert!(sink.0.lock().iter().all(|t| t.yuv.is_none()));
        let info = m.compositor();
        assert!(info.on_gpu && info.failure.is_none(), "{info:?}");
        let ticks = sink.0.lock();
        for w in ticks.windows(2) {
            assert!(w[1].index > w[0].index, "índices em ordem");
        }
        assert!(ticks.iter().all(|t| t.audio.len() == 1600 * 2));
        // Algum quadro saiu no meio do Fade (nem a nem b puros).
        let (pa, pb) = (pattern(96, 54, 1), pattern(96, 54, 2));
        assert!(
            ticks.iter().any(|t| *t.video != *pa && *t.video != *pb),
            "nenhum quadro da transição chegou à saída"
        );
    }
}
