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
}

fn upload(
    ctx: &egui::Context,
    slot: &mut Option<FrameTexture>,
    name: &str,
    frame: Option<(u64, Arc<VideoFrame>)>,
) {
    let Some((seq, frame)) = frame else {
        *slot = None;
        return;
    };
    if slot.as_ref().is_some_and(|t| t.seq == seq) {
        return;
    }
    let size = [frame.width() as usize, frame.height() as usize];
    // Os quadros são opacos: RGBA "pré-multiplicado" == RGBA comum (sem conversão).
    let image = ColorImage::from_rgba_premultiplied(size, frame.data());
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

    /// Remove miniaturas de entradas que não existem mais.
    pub(crate) fn retain_thumbs(&mut self, alive: &[InputId]) {
        self.thumbs.retain(|id, _| alive.contains(id));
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
