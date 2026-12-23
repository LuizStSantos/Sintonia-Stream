//! Cache de texturas: envia quadros para a GPU somente quando mudam.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{ColorImage, TextureHandle, TextureOptions};
use sintonia_engine::core::{InputId, VideoFrame};

struct FrameTexture {
    seq: u64,
    handle: TextureHandle,
}

/// Texturas do Preview, Program e miniaturas das entradas.
#[derive(Default)]
pub(crate) struct TextureCache {
    preview: Option<FrameTexture>,
    program: Option<FrameTexture>,
    thumbs: HashMap<InputId, FrameTexture>,
    /// Janelas de monitor das entradas (quadro em tamanho cheio).
    monitors: HashMap<InputId, FrameTexture>,
    /// Desenho do Composer (com transparência).
    composer: Option<FrameTexture>,
    /// Saída vertical 9:16 (prévia).
    vertical: Option<FrameTexture>,
    /// Miniaturas dos modelos da vertical (janela da vertical).
    vertical_models: [Option<FrameTexture>; 4],
}

fn upload(
    ctx: &egui::Context,
    slot: &mut Option<FrameTexture>,
    name: &str,
    frame: Option<(u64, Arc<VideoFrame>)>,
) {
    upload_with(ctx, slot, name, frame, false);
}

fn upload_with(
    ctx: &egui::Context,
    slot: &mut Option<FrameTexture>,
    name: &str,
    frame: Option<(u64, Arc<VideoFrame>)>,
    straight_alpha: bool,
) {
    let Some((seq, frame)) = frame else {
        *slot = None;
        return;
    };
    if slot.as_ref().is_some_and(|t| t.seq == seq) {
        return;
    }
    // Quadro cru (mixer na placa) ainda sem RGBA: a conta (um ajuste de
    // imagem em 1080p leva dezenas de ms) vai para outra thread e a tela fica
    // com a imagem que já tem; o quadro aparece numa das próximas pinturas.
    if !frame.prepare_rgba() {
        return;
    }
    let size = [frame.width() as usize, frame.height() as usize];
    // Quadros de vídeo são opacos (ou transparentes com cor zero): RGBA
    // "pré-multiplicado" == RGBA comum, sem conversão. Grafismos têm meio-alfa.
    let image = if straight_alpha {
        ColorImage::from_rgba_unmultiplied(size, frame.data())
    } else {
        ColorImage::from_rgba_premultiplied(size, frame.data())
    };
    match slot {
        Some(t) => {
            t.handle.set(image, TextureOptions::LINEAR);
            t.seq = seq;
        }
        None => {
            *slot = Some(FrameTexture {
                seq,
                handle: ctx.load_texture(name, image, TextureOptions::LINEAR),
            });
        }
    }
}

impl TextureCache {
    pub(crate) fn update_preview(
        &mut self,
        ctx: &egui::Context,
        f: Option<(u64, Arc<VideoFrame>)>,
    ) {
        upload(ctx, &mut self.preview, "preview", f);
    }

    pub(crate) fn update_program(
        &mut self,
        ctx: &egui::Context,
        f: Option<(u64, Arc<VideoFrame>)>,
    ) {
        upload(ctx, &mut self.program, "program", f);
    }

    pub(crate) fn update_thumb(
        &mut self,
        ctx: &egui::Context,
        id: InputId,
        f: Option<(u64, Arc<VideoFrame>)>,
    ) {
        let mut slot = self.thumbs.remove(&id);
        upload(ctx, &mut slot, &format!("thumb-{}", id.raw()), f);
        if let Some(t) = slot {
            self.thumbs.insert(id, t);
        }
    }

    pub(crate) fn update_monitor(
        &mut self,
        ctx: &egui::Context,
        id: InputId,
        f: Option<(u64, Arc<VideoFrame>)>,
    ) {
        let mut slot = self.monitors.remove(&id);
        upload(ctx, &mut slot, &format!("monitor-{}", id.raw()), f);
        if let Some(t) = slot {
            self.monitors.insert(id, t);
        }
    }

    pub(crate) fn update_composer(
        &mut self,
        ctx: &egui::Context,
        f: Option<(u64, Arc<VideoFrame>)>,
    ) {
        if f.is_some() {
            upload_with(ctx, &mut self.composer, "composer", f, true);
        }
    }

    pub(crate) fn update_vertical(
        &mut self,
        ctx: &egui::Context,
        f: Option<(u64, Arc<VideoFrame>)>,
    ) {
        upload(ctx, &mut self.vertical, "vertical", f);
    }

    pub(crate) fn vertical(&self) -> Option<&TextureHandle> {
        self.vertical.as_ref().map(|t| &t.handle)
    }

    /// Miniaturas dos 4 modelos (na ordem de `VerticalModel::ALL`).
    pub(crate) fn update_vertical_models(
        &mut self,
        ctx: &egui::Context,
        seq: u64,
        frames: Vec<Arc<VideoFrame>>,
    ) {
        for (slot, (i, f)) in self
            .vertical_models
            .iter_mut()
            .zip(frames.into_iter().enumerate())
        {
            upload(ctx, slot, &format!("vertical-modelo-{i}"), Some((seq, f)));
        }
    }

    pub(crate) fn vertical_model(&self, i: usize) -> Option<&TextureHandle> {
        self.vertical_models.get(i)?.as_ref().map(|t| &t.handle)
    }

    /// Remove miniaturas e monitores de entradas que não existem mais.
    pub(crate) fn retain_thumbs(&mut self, alive: &[InputId]) {
        self.thumbs.retain(|id, _| alive.contains(id));
    }

    /// Libera as janelas de monitor fechadas.
    pub(crate) fn retain_monitors(&mut self, open: &[InputId]) {
        self.monitors.retain(|id, _| open.contains(id));
    }

    pub(crate) fn monitor(&self, id: InputId) -> Option<&TextureHandle> {
        self.monitors.get(&id).map(|t| &t.handle)
    }

    pub(crate) fn composer(&self) -> Option<&TextureHandle> {
        self.composer.as_ref().map(|t| &t.handle)
    }

    pub(crate) fn preview(&self) -> Option<&TextureHandle> {
        self.preview.as_ref().map(|t| &t.handle)
    }

    pub(crate) fn program(&self) -> Option<&TextureHandle> {
        self.program.as_ref().map(|t| &t.handle)
    }

    pub(crate) fn thumb(&self, id: InputId) -> Option<&TextureHandle> {
        self.thumbs.get(&id).map(|t| &t.handle)
    }
}
