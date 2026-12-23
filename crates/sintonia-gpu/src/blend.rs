//! Placa aberta ([`GpuContext`]) e o Fade feito nela ([`GpuBlender`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use parking_lot::Mutex;
use sintonia_core::VideoFrame;

use crate::adapter::{GpuAdapter, GpuScan};
use crate::{GpuError, GpuResult};

/// Quanto esperar a placa terminar um quadro antes de desistir.
const WAIT: Duration = Duration::from_secs(5);

/// Uma placa de vídeo aberta. Clonar divide a mesma placa (o mixer e a
/// janela desenham no mesmo `Device`, e as imagens de um servem ao outro).
#[derive(Clone)]
pub struct GpuContext {
    adapter: GpuAdapter,
    instance: wgpu::Instance,
    handle: wgpu::Adapter,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    max_texture: u32,
    /// Último erro que a placa avisou fora de hora (o padrão da `wgpu` seria
    /// fechar o programa; aqui vira erro na próxima chamada).
    error: Arc<Mutex<Option<String>>>,
    lost: Arc<AtomicBool>,
}

impl std::fmt::Debug for GpuContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuContext")
            .field("adapter", &self.adapter)
            .field("max_texture", &self.max_texture)
            .finish_non_exhaustive()
    }
}

impl GpuScan {
    /// Abre a placa `index` de [`GpuScan::adapters`]. Espera o driver.
    pub fn open(&self, index: usize) -> GpuResult<GpuContext> {
        let (info, (instance, handle)) = self
            .handle(index)
            .ok_or_else(|| GpuError::Open(format!("nº {index}"), "não existe".to_owned()))?;
        let limits = wgpu::Limits::downlevel_webgl2_defaults()
            .using_resolution(handle.limits())
            .using_alignment(handle.limits());
        let desc = wgpu::DeviceDescriptor {
            label: Some("sintonia"),
            required_limits: limits,
            ..Default::default()
        };
        let (device, queue) = pollster::block_on(handle.request_device(&desc))
            .map_err(|e| GpuError::Open(info.name.clone(), e.to_string()))?;
        let error: Arc<Mutex<Option<String>>> = Arc::default();
        let lost = Arc::new(AtomicBool::new(false));
        {
            let error = Arc::clone(&error);
            device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
                tracing::error!("placa de vídeo: {e}");
                *error.lock() = Some(e.to_string());
            }));
        }
        {
            let lost = Arc::clone(&lost);
            device.set_device_lost_callback(move |reason, msg| {
                // Fechar a placa de propósito também passa por aqui.
                if reason != wgpu::DeviceLostReason::Destroyed {
                    tracing::warn!("placa de vídeo perdida ({reason:?}): {msg}");
                }
                lost.store(true, Ordering::Release);
            });
        }
        Ok(GpuContext {
            adapter: info.clone(),
            instance: instance.clone(),
            handle: handle.clone(),
            max_texture: device.limits().max_texture_dimension_2d,
            device,
            queue,
            error,
            lost,
        })
    }
}

impl GpuContext {
    /// A placa aberta.
    pub fn adapter(&self) -> &GpuAdapter {
        &self.adapter
    }

    /// A mesma placa (o mesmo `Device`) que `other`.
    pub fn same_device(&self, other: &GpuContext) -> bool {
        self.device == other.device
    }

    /// As peças da `wgpu` para a janela desenhar nesta placa (o eframe com
    /// `WgpuSetup::Existing`). Ver [`ScreenDevice`].
    pub fn screen_device(&self) -> ScreenDevice {
        ScreenDevice {
            label: self.adapter.name.clone(),
            instance: self.instance.clone(),
            adapter: self.handle.clone(),
            device: self.device.clone(),
            queue: self.queue.clone(),
        }
    }

    /// Maior largura/altura de imagem que a placa aceita.
    pub fn max_texture(&self) -> u32 {
        self.max_texture
    }

    /// Erro avisado pela placa desde a última chamada, se houve.
    pub(crate) fn check(&self) -> GpuResult<()> {
        if self.lost.load(Ordering::Acquire) {
            return Err(GpuError::Lost(self.adapter.name.clone()));
        }
        match self.error.lock().take() {
            Some(e) => Err(GpuError::Rejected(e)),
            None => Ok(()),
        }
    }

    /// Prepara o Fade em quadros `width`×`height`.
    pub fn blender(&self, width: u32, height: u32) -> GpuResult<GpuBlender> {
        GpuBlender::new(self, width, height)
    }
}

/// A placa aberta, nas peças que o eframe pede para a janela desenhar nela
/// (fase 2 do ADR 0006). É o único jeito de a `wgpu` sair deste crate: a
/// interface só repassa isto ao eframe e registra as imagens de
/// [`crate::GpuScreen`].
#[derive(Clone)]
pub struct ScreenDevice {
    /// Nome da placa (para o log e a tela).
    pub label: String,
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl std::fmt::Debug for ScreenDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScreenDevice")
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// Fade entre dois quadros RGBA na placa, com tudo pronto para um tamanho:
/// as duas imagens de entrada, a de saída e a área de leitura.
#[derive(Debug)]
pub struct GpuBlender {
    width: u32,
    height: u32,
    /// Bytes por linha na leitura: a placa exige múltiplos de 256.
    padded_row: u32,
    a: wgpu::Texture,
    b: wgpu::Texture,
    target: wgpu::Texture,
    params: wgpu::Buffer,
    readback: wgpu::Buffer,
    bind: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
}

impl GpuBlender {
    fn new(ctx: &GpuContext, width: u32, height: u32) -> GpuResult<Self> {
        if width == 0 || height == 0 || width.max(height) > ctx.max_texture {
            return Err(GpuError::TooLarge(width, height, ctx.max_texture));
        }
        let device = &ctx.device;
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = |label, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage,
                view_formats: &[],
            })
        };
        let input = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let a = texture("fade-a", input);
        let b = texture("fade-b", input);
        let target = texture(
            "fade-saida",
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fade-peso"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let padded_row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fade-leitura"),
            size: u64::from(padded_row) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fade"),
            entries: &[
                tex_entry(0),
                tex_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let view_a = a.create_view(&wgpu::TextureViewDescriptor::default());
        let view_b = b.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fade"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view_a),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view_b),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: params.as_entire_binding(),
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("blend.wgsl"));
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fade"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fade"),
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
        ctx.check()?;
        Ok(Self {
            width,
            height,
            padded_row,
            a,
            b,
            target,
            params,
            readback,
            bind,
            pipeline,
        })
    }

    /// `a·(1−t) + b·t` na placa, devolvendo o quadro pronto. **Espera a
    /// placa** (envia os dois quadros, desenha e lê de volta).
    pub fn blend(
        &mut self,
        ctx: &GpuContext,
        a: &VideoFrame,
        b: &VideoFrame,
        t: f32,
    ) -> GpuResult<VideoFrame> {
        for f in [a, b] {
            if (f.width(), f.height()) != (self.width, self.height) {
                return Err(GpuError::WrongSize(
                    f.width(),
                    f.height(),
                    self.width,
                    self.height,
                ));
            }
        }
        let size = wgpu::Extent3d {
            width: self.width,
            height: self.height,
            depth_or_array_layers: 1,
        };
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(self.width * 4),
            rows_per_image: Some(self.height),
        };
        for (tex, frame) in [(&self.a, a), (&self.b, b)] {
            ctx.queue
                .write_texture(tex.as_image_copy(), frame.data(), layout, size);
        }
        // Mesmo peso do processador: (t·256) truncado.
        let weight = (t.clamp(0.0, 1.0) * 256.0) as u32;
        let mut params = [0u8; 16];
        params[..4].copy_from_slice(&weight.to_le_bytes());
        ctx.queue.write_buffer(&self.params, 0, &params);

        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("fade"),
            });
        {
            let view = self
                .target
                .create_view(&wgpu::TextureViewDescriptor::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fade"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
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
            pass.set_bind_group(0, &self.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            self.target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: Some(self.height),
                },
            },
            size,
        );
        let index = ctx.queue.submit([encoder.finish()]);

        let (tx, rx) = mpsc::channel();
        self.readback.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        ctx.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: Some(WAIT),
            })
            .map_err(|e| match e {
                wgpu::PollError::Timeout => GpuError::Timeout,
                other => GpuError::Rejected(other.to_string()),
            })?;
        ctx.check()?;
        match rx.try_recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(GpuError::Rejected(e.to_string())),
            Err(_) => return Err(GpuError::Timeout),
        }
        let row = self.width as usize * 4;
        let mut out = Vec::with_capacity(row * self.height as usize);
        {
            let view = self
                .readback
                .get_mapped_range(..)
                .map_err(|e| GpuError::Rejected(e.to_string()))?;
            for line in view.chunks(self.padded_row as usize) {
                out.extend_from_slice(&line[..row]);
            }
        }
        self.readback.unmap();
        VideoFrame::new(self.width, self.height, out).map_err(|e| GpuError::Rejected(e.to_string()))
    }
}
