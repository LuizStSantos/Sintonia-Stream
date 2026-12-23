//! As imagens da tela (fase 2 do ADR 0006).
//!
//! Com a janela desenhando na mesma placa do mixer (eframe com a `wgpu`), o
//! Preview e o Output de cada quadro são copiados, **dentro da placa**, para
//! uma imagem fixa de cada monitor. A janela registra essas duas imagens uma
//! vez e mostra direto delas: nada volta para a memória nem sobe de novo só
//! para a tela (em 1080p eram ~8 MB por monitor e por quadro, cada sentido).
//!
//! A placa só copia enquanto a janela olha ([`GpuScreen::watch`] a cada
//! pintura): minimizada, ou com a janela no OpenGL, não custa nada.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use sintonia_core::VideoFrame;

use crate::{GpuError, GpuResult};

/// Sem a janela olhar há mais que isso, a placa para de copiar.
const WATCH: Duration = Duration::from_secs(1);

/// Qual monitor da tela.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScreenMonitor {
    Preview,
    Program,
}

impl ScreenMonitor {
    pub(crate) fn index(self) -> usize {
        match self {
            Self::Preview => 0,
            Self::Program => 1,
        }
    }
}

struct Monitor {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// Quadros já escritos (0 = ainda nada).
    frames: AtomicU64,
    /// O último quadro não coube (tamanho diferente do projeto): a janela
    /// mostra o da memória, que nesse caso sempre vem.
    off: AtomicBool,
}

/// O Preview e o Output na placa, prontos para a janela. Criado pelo
/// [`crate::GpuCompositor`] e dividido com a interface pela engine.
pub struct GpuScreen {
    width: u32,
    height: u32,
    device: wgpu::Device,
    monitors: [Monitor; 2],
    start: Instant,
    /// Quando a janela olhou pela última vez (ms desde `start` + 1; 0 = nunca).
    watched: AtomicU64,
}

impl std::fmt::Debug for GpuScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuScreen")
            .field("size", &(self.width, self.height))
            .field("frames", &self.frames(ScreenMonitor::Program))
            .finish_non_exhaustive()
    }
}

impl GpuScreen {
    pub(crate) fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let monitor = |label| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                // O formato que a interface (egui) espera: valores de vídeo
                // como estão, sem conversão de gama.
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            Monitor {
                texture,
                view,
                frames: AtomicU64::new(0),
                off: AtomicBool::new(false),
            }
        };
        Self {
            width,
            height,
            device: device.clone(),
            monitors: [monitor("tela-preview"), monitor("tela-output")],
            start: Instant::now(),
            watched: AtomicU64::new(0),
        }
    }

    /// Tamanho das imagens (o do projeto).
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// A imagem do monitor, para a janela registrar (uma vez).
    pub fn view(&self, monitor: ScreenMonitor) -> &wgpu::TextureView {
        &self.monitor(monitor).view
    }

    /// A imagem do monitor já tem o quadro atual. Senão (nada ainda, ou o
    /// quadro não coube) a janela mostra o da memória.
    pub fn shows(&self, monitor: ScreenMonitor) -> bool {
        let m = self.monitor(monitor);
        m.frames.load(Ordering::Acquire) > 0 && !m.off.load(Ordering::Acquire)
    }

    /// Quadros já escritos no monitor.
    pub fn frames(&self, monitor: ScreenMonitor) -> u64 {
        self.monitor(monitor).frames.load(Ordering::Acquire)
    }

    /// A janela está olhando: a placa continua copiando por mais um tempo.
    /// Chame a cada pintura que mostra estas imagens.
    pub fn watch(&self) {
        self.watched.store(self.now(), Ordering::Release);
    }

    /// As imagens estão nesta placa (o `Device` da janela).
    pub fn same_device(&self, device: &wgpu::Device) -> bool {
        self.device == *device
    }

    /// A janela olhou há pouco.
    pub(crate) fn watched(&self) -> bool {
        let last = self.watched.load(Ordering::Acquire);
        last > 0 && self.now().saturating_sub(last) <= WATCH.as_millis() as u64
    }

    pub(crate) fn texture(&self, monitor: ScreenMonitor) -> &wgpu::Texture {
        &self.monitor(monitor).texture
    }

    /// Mais um quadro escrito no monitor (cópia ou envio).
    pub(crate) fn wrote(&self, monitor: ScreenMonitor) {
        let m = self.monitor(monitor);
        m.off.store(false, Ordering::Release);
        m.frames.fetch_add(1, Ordering::AcqRel);
    }

    /// O quadro do monitor não coube: a janela usa o da memória.
    pub(crate) fn skip(&self, monitor: ScreenMonitor) {
        self.monitor(monitor).off.store(true, Ordering::Release);
    }

    fn monitor(&self, monitor: ScreenMonitor) -> &Monitor {
        match monitor {
            ScreenMonitor::Preview => &self.monitors[0],
            ScreenMonitor::Program => &self.monitors[1],
        }
    }

    fn now(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX - 1) + 1
    }

    /// O que está no monitor agora, lido de volta. Para testes e para o
    /// soak (a janela nunca lê): **espera**. `queue` é a da placa da janela
    /// ([`crate::ScreenDevice`]).
    pub fn read(&self, queue: &wgpu::Queue, monitor: ScreenMonitor) -> GpuResult<VideoFrame> {
        let data = self.read_back(queue, monitor)?;
        VideoFrame::new(self.width, self.height, data)
            .map_err(|e| GpuError::Rejected(e.to_string()))
    }

    /// Lê a imagem do monitor de volta (RGBA, linha a linha): **espera**.
    pub(crate) fn read_back(
        &self,
        queue: &wgpu::Queue,
        monitor: ScreenMonitor,
    ) -> GpuResult<Vec<u8>> {
        let row = self.width * 4;
        let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tela-leitura"),
            size: u64::from(padded) * u64::from(self.height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("tela-leitura"),
            });
        encoder.copy_texture_to_buffer(
            self.texture(monitor).as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(5)),
            })
            .map_err(|_| GpuError::Timeout)?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| GpuError::Timeout)?
            .map_err(|e| GpuError::Rejected(e.to_string()))?;
        let mut data = Vec::with_capacity((row * self.height) as usize);
        {
            let view = buffer
                .get_mapped_range(..)
                .map_err(|e| GpuError::Rejected(e.to_string()))?;
            for line in view.chunks(padded as usize) {
                data.extend_from_slice(line.get(..row as usize).unwrap_or(line));
            }
        }
        buffer.unmap();
        Ok(data)
    }
}
