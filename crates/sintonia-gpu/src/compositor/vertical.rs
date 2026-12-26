//! A saída vertical 9:16 na placa ([`VerticalJob`] do mixer).
//!
//! A vertical é desenhada a partir da combinação de camadas dela, já na
//! placa (o Program não volta para a memória por causa dela), com o plano de
//! `sintonia_mixer::vertical` — as tabelas de cada coluna e linha, os blocos
//! do desfoque e quanto o fundo escurece. As contas do shader
//! (`vertical.wgsl`) são as do processador, em inteiros: o resultado é igual
//! ponto a ponto.
//!
//! Cada tamanho (a vertical inteira, a prévia da tela) tem a área dele
//! ([`Stage`]): a imagem desenhada, as tabelas, a versão pequena do desfoque
//! e os grupos de leitura. Tabelas e parâmetros só sobem quando os ajustes
//! mudam; a arte do "Fundo da marca", só quando é outra.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use sintonia_core::vertical::{VerticalModel, VerticalSettings};
use sintonia_core::{VideoFrame, YuvFormat};
use sintonia_mixer::VerticalJob;
use sintonia_mixer::vertical::{Backdrop, Plan, Scale};

use super::{Cmd, GpuCompositor, Image, Src, frame_size, read};

/// Tamanhos de vertical na placa ao mesmo tempo (em geral dois: a inteira e
/// a prévia da tela).
const MAX_STAGES: usize = 4;
/// Bytes dos parâmetros (`Params` em `vertical.wgsl`).
const PARAMS_SIZE: u64 = 64;
/// Linhas das tabelas (ver `vertical.wgsl`).
const MAP_ROWS: u32 = 6;

/// O que se lê de volta de uma vertical desenhada: índices nas imagens e
/// nas leituras YUV do quadro.
#[derive(Debug, Clone, Default)]
pub(super) struct VerticalReads {
    pub(super) rgba: Option<usize>,
    pub(super) yuv: Vec<usize>,
    pub(super) preview: Option<usize>,
}

/// Os passos da vertical (compilados ao abrir) e o que já está na placa.
pub(super) struct VerticalGpu {
    draw: wgpu::RenderPipeline,
    blocks: wgpu::RenderPipeline,
    boxes: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    /// No lugar de uma imagem que o passo não usa.
    empty: wgpu::TextureView,
    pub(super) stages: Vec<Stage>,
    /// A arte do "Fundo da marca" na placa.
    art: Option<Art>,
}

struct Art {
    /// Qual quadro é (sem segurá-lo).
    frame: Weak<VideoFrame>,
    view: wgpu::TextureView,
    _texture: wgpu::Texture,
}

/// A vertical num tamanho.
pub(super) struct Stage {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) texture: wgpu::Texture,
    pub(super) view: wgpu::TextureView,
    maps: wgpu::Texture,
    maps_view: wgpu::TextureView,
    maps_width: u32,
    params: wgpu::Buffer,
    /// Os ajustes e o tamanho da arte de que saiu o plano.
    key: Option<(VerticalSettings, Option<(u32, u32)>)>,
    plan: Option<Plan>,
    /// A versão pequena do desfoque (duas imagens: as caixas vão e voltam).
    small: Option<Small>,
    /// Grupos de leitura de cada Program (uma entrada ou uma imagem de
    /// trabalho): refeitos quando o fundo muda.
    groups: HashMap<(Src, Step), wgpu::BindGroup>,
}

struct Small {
    size: (u32, u32),
    a: (wgpu::Texture, wgpu::TextureView),
    b: (wgpu::Texture, wgpu::TextureView),
    /// As duas caixas: de `a` para `b` e de volta.
    boxes: Option<[wgpu::BindGroup; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Step {
    Blocks,
    Draw,
}

impl VerticalGpu {
    /// Compila os passos (ao abrir a placa, fora da thread do mixer).
    pub(super) fn new(device: &wgpu::Device) -> Self {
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
            label: Some("mixer-vertical"),
            entries: &[
                tex_entry(0, float),
                tex_entry(1, float),
                tex_entry(2, wgpu::TextureSampleType::Uint),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(PARAMS_SIZE),
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("../vertical.wgsl"));
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mixer-vertical"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mixer-vertical"),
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
            })
        };
        let (_, empty) = image(
            device,
            "mixer-vertical-vazio",
            (1, 1),
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING,
        );
        Self {
            draw: pipeline("fs_draw"),
            blocks: pipeline("fs_blocks"),
            boxes: pipeline("fs_box"),
            layout,
            empty,
            stages: Vec::new(),
            art: None,
        }
    }

    /// Prepara os grupos de leitura da área `stage` para o Program em `src`
    /// (`view`). Antes de gravar os passos do quadro.
    pub(super) fn bind(
        &mut self,
        device: &wgpu::Device,
        stage: usize,
        src: Src,
        view: &wgpu::TextureView,
    ) -> Result<(), String> {
        let layout = &self.layout;
        let empty = &self.empty;
        let s = self
            .stages
            .get_mut(stage)
            .ok_or_else(|| "vertical sem área".to_owned())?;
        let plan = s
            .plan
            .as_ref()
            .ok_or_else(|| "vertical sem plano".to_owned())?;
        let blurred = matches!(plan.backdrop, Backdrop::Blurred(..));
        let background = match &plan.backdrop {
            Backdrop::Blurred(..) => s.small.as_ref().map(|m| &m.a.1),
            Backdrop::Art(_) => self.art.as_ref().map(|a| &a.view),
            Backdrop::Crop(_) | Backdrop::Color(_) => Some(empty),
        }
        .ok_or_else(|| "fundo da vertical sumiu".to_owned())?;
        if blurred && !s.groups.contains_key(&(src, Step::Blocks)) {
            let g = group(device, layout, view, empty, &s.maps_view, &s.params);
            s.groups.insert((src, Step::Blocks), g);
        }
        if !s.groups.contains_key(&(src, Step::Draw)) {
            let g = group(device, layout, view, background, &s.maps_view, &s.params);
            s.groups.insert((src, Step::Draw), g);
        }
        if let Some(small) = s.small.as_mut().filter(|m| blurred && m.boxes.is_none()) {
            small.boxes = Some([
                group(device, layout, &small.a.1, empty, &s.maps_view, &s.params),
                group(device, layout, &small.b.1, empty, &s.maps_view, &s.params),
            ]);
        }
        Ok(())
    }

    /// Grava os passos da vertical `stage` a partir do Program em `src`.
    pub(super) fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        stage: usize,
        src: Src,
    ) -> Result<(), String> {
        let missing = || "vertical sem grupo".to_owned();
        let s = self.stages.get(stage).ok_or_else(missing)?;
        let plan = s.plan.as_ref().ok_or_else(missing)?;
        if matches!(plan.backdrop, Backdrop::Blurred(..)) {
            let small = s.small.as_ref().ok_or_else(missing)?;
            let [to_b, to_a] = small.boxes.as_ref().ok_or_else(missing)?;
            let blocks = s.groups.get(&(src, Step::Blocks)).ok_or_else(missing)?;
            run(encoder, &small.a.1, &self.blocks, blocks);
            run(encoder, &small.b.1, &self.boxes, to_b);
            run(encoder, &small.a.1, &self.boxes, to_a);
        }
        let draw = s.groups.get(&(src, Step::Draw)).ok_or_else(missing)?;
        run(encoder, &s.view, &self.draw, draw);
        Ok(())
    }

    /// Põe a arte na placa (se ainda não é esta). Trocou: os grupos que
    /// liam a antiga são refeitos.
    fn upload_art(&mut self, ctx: &crate::blend::GpuContext, art: &Arc<VideoFrame>) {
        if self
            .art
            .as_ref()
            .is_some_and(|a| std::ptr::eq(a.frame.as_ptr(), Arc::as_ptr(art)))
        {
            return;
        }
        let size = (art.width(), art.height());
        let (texture, view) = image(
            &ctx.device,
            "mixer-vertical-arte",
            size,
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        ctx.queue.write_texture(
            texture.as_image_copy(),
            art.data(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.0 * 4),
                rows_per_image: Some(size.1),
            },
            frame_size(size.0, size.1),
        );
        self.art = Some(Art {
            frame: Arc::downgrade(art),
            view,
            _texture: texture,
        });
        for s in &mut self.stages {
            s.groups.clear();
        }
    }
}

impl Stage {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let (texture, view) = image(
            device,
            "mixer-vertical",
            (width, height),
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        );
        let maps_width = width.max(height).max(1);
        let (maps, maps_view) = maps_image(device, maps_width);
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mixer-vertical"),
            size: PARAMS_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            width,
            height,
            texture,
            view,
            maps,
            maps_view,
            maps_width,
            params,
            key: None,
            plan: None,
            small: None,
            groups: HashMap::new(),
        }
    }

    /// Sobe as tabelas e os parâmetros de `plan`. `None` = não cabe na placa.
    fn load(&mut self, ctx: &crate::blend::GpuContext, plan: &Plan) -> Option<()> {
        let blur = match &plan.backdrop {
            Backdrop::Blurred(blur, _) => Some(blur),
            _ => None,
        };
        let need = blur.map_or(0, |b| b.width.max(b.height));
        let need = need.max(self.width).max(self.height).max(1);
        if need > ctx.max_texture() {
            return None;
        }
        if need > self.maps_width {
            (self.maps, self.maps_view) = maps_image(&ctx.device, need);
            self.maps_width = need;
        }
        // Versão pequena do desfoque no tamanho dela.
        match blur {
            Some(b)
                if self
                    .small
                    .as_ref()
                    .is_none_or(|m| m.size != (b.width, b.height)) =>
            {
                let small = |label| {
                    image(
                        &ctx.device,
                        label,
                        (b.width, b.height),
                        wgpu::TextureFormat::Rgba8Unorm,
                        wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                    )
                };
                self.small = Some(Small {
                    size: (b.width, b.height),
                    a: small("mixer-vertical-desfoque"),
                    b: small("mixer-vertical-desfoque"),
                    boxes: None,
                });
            }
            Some(_) => {}
            None => self.small = None,
        }

        // Tabelas: uma linha por tabela, quatro números por ponto.
        let mw = self.maps_width as usize;
        let mut words = vec![0u32; MAP_ROWS as usize * mw * 4];
        let mut put = |row: usize, entries: &[[u32; 3]]| {
            for (i, e) in entries.iter().take(mw).enumerate() {
                let at = (row * mw + i) * 4;
                if let Some(dst) = words.get_mut(at..at + 3) {
                    dst.copy_from_slice(e);
                }
            }
        };
        let (mode, keep, bg, color) = match &plan.backdrop {
            Backdrop::Crop(s) => (0u32, s.keep, Some(s), [0; 3]),
            Backdrop::Blurred(_, s) => (1, s.keep, Some(s), [0; 3]),
            Backdrop::Art(s) => (2, s.keep, Some(s), [0; 3]),
            Backdrop::Color(c) => (3, 256, None, *c),
        };
        if let Some(s) = bg {
            put(0, &s.cols);
            put(1, &s.rows);
        }
        if let Some((_, s)) = &plan.band {
            put(2, &s.cols);
            put(3, &s.rows);
        }
        if let Some(b) = blur {
            put(4, &b.cols);
            put(5, &b.rows);
        }
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        ctx.queue.write_texture(
            self.maps.as_image_copy(),
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.maps_width * 16),
                rows_per_image: Some(MAP_ROWS),
            },
            frame_size(self.maps_width, MAP_ROWS),
        );

        let len = |v: &[[u32; 3]]| u32::try_from(v.len()).unwrap_or(u32::MAX);
        let (band_y0, band) = plan
            .band
            .as_ref()
            .map_or((0, None), |(y0, s)| (*y0, Some(s)));
        let params: [u32; 16] = [
            mode,
            keep,
            band_y0,
            band.map_or(0, |s| len(&s.rows)),
            u32::from(color[0]) | u32::from(color[1]) << 8 | u32::from(color[2]) << 16,
            bg.map_or(0, |s: &Scale| len(&s.cols)),
            bg.map_or(0, |s: &Scale| len(&s.rows)),
            band.map_or(0, |s| len(&s.cols)),
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        let bytes: Vec<u8> = params.iter().flat_map(|w| w.to_le_bytes()).collect();
        ctx.queue.write_buffer(&self.params, 0, &bytes);
        self.groups.clear();
        if let Some(small) = &mut self.small {
            small.boxes = None;
        }
        Some(())
    }
}

impl GpuCompositor {
    /// Planeja a vertical `job` a partir do Program em `src`: os passos e as
    /// leituras (inteira em RGBA e em YUV, prévia). `None` = não dá para
    /// desenhar na placa (quem pediu desenha no processador).
    pub(super) fn plan_vertical(
        &mut self,
        cmds: &mut Vec<Cmd>,
        images: &mut Vec<Image>,
        yuv: &mut Vec<(YuvFormat, (u32, u32))>,
        src: Src,
        job: &VerticalJob,
    ) -> Option<VerticalReads> {
        let whole = job.rgba || !job.yuv.is_empty();
        let full = match whole {
            true => Some(self.vertical_stage(job, job.width, job.height)?),
            false => None,
        };
        let preview = match job.preview {
            Some((w, h)) => Some(self.vertical_stage(job, w, h)?),
            None => None,
        };
        let dims = (job.width, job.height);
        for format in &job.yuv {
            self.yuv_for(format.layout, dims)?;
        }
        let mut reads = VerticalReads::default();
        if let Some(stage) = full {
            cmds.push(Cmd::Vertical { src, stage });
            let at = Src::Vertical(stage);
            if job.rgba {
                reads.rgba = Some(read(cmds, images, at));
            }
            for &format in &job.yuv {
                cmds.push(Cmd::Yuv {
                    src: at,
                    image: yuv.len(),
                    format,
                });
                reads.yuv.push(yuv.len());
                yuv.push((format, dims));
            }
        }
        if let Some(stage) = preview {
            // Prévia do tamanho da inteira: a mesma imagem.
            if full != Some(stage) {
                cmds.push(Cmd::Vertical { src, stage });
            }
            reads.preview = Some(read(cmds, images, Src::Vertical(stage)));
        }
        Some(reads)
    }

    /// A área da vertical `width`×`height` pronta para `job` (plano, tabelas e
    /// arte na placa). `None` = não cabe na placa.
    fn vertical_stage(&mut self, job: &VerticalJob, width: u32, height: u32) -> Option<usize> {
        let max = self.ctx.max_texture();
        if width < 2 || height < 2 || width.max(height) > max {
            return None;
        }
        let art = job
            .art
            .as_ref()
            .filter(|_| job.look.model == VerticalModel::FundoDaMarca);
        if let Some(art) = art {
            if art.width() == 0 || art.height() == 0 || art.width().max(art.height()) > max {
                return None;
            }
            self.vertical.upload_art(&self.ctx, art);
        }
        let index = match self
            .vertical
            .stages
            .iter()
            .position(|s| (s.width, s.height) == (width, height))
        {
            Some(i) => i,
            None if self.vertical.stages.len() < MAX_STAGES => {
                let stage = Stage::new(&self.ctx.device, width, height);
                self.vertical.stages.push(stage);
                self.vertical.stages.len() - 1
            }
            None => return None,
        };
        let art_size = art.map(|a| (a.width(), a.height()));
        let src = (self.width, self.height);
        let stage = self.vertical.stages.get_mut(index)?;
        let same = stage
            .key
            .as_ref()
            .is_some_and(|(look, size)| *look == job.look && *size == art_size);
        if !same {
            let look = VerticalJob {
                art: art.cloned(),
                ..job.clone()
            };
            let plan = look.plan(src, width, height);
            stage.load(&self.ctx, &plan)?;
            stage.key = Some((job.look.clone(), art_size));
            stage.plan = Some(plan);
        }
        Some(index)
    }
}

/// Uma imagem da placa e a vista dela.
fn image(
    device: &wgpu::Device,
    label: &str,
    (width, height): (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: frame_size(width, height),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

/// As tabelas da vertical: `width` pontos por linha.
fn maps_image(device: &wgpu::Device, width: u32) -> (wgpu::Texture, wgpu::TextureView) {
    image(
        device,
        "mixer-vertical-tabelas",
        (width, MAP_ROWS),
        wgpu::TextureFormat::Rgba32Uint,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    )
}

fn group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    a: &wgpu::TextureView,
    b: &wgpu::TextureView,
    maps: &wgpu::TextureView,
    params: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("mixer-vertical"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(a),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(b),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(maps),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: params.as_entire_binding(),
            },
        ],
    })
}

/// Um passo que cobre `target` inteira.
fn run(
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    group: &wgpu::BindGroup,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("mixer-vertical"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.draw(0..3, 0..1);
}
