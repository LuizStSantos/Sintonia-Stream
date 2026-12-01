//! Ramos comuns a todas as entradas.
//!
//! ```text
//! origem ─┬─ vídeo: queue [imagefreeze] videoconvert videoscale caps(RGBA WxH) tee
//!         │          ├─ queue appsink(video)      → SourceHandle.video (mixer)
//!         │          └─ queue videorate(10fps) videoscale caps(RGBA 320xN) appsink(thumb)
//!         └─ áudio: queue audioconvert audioresample caps(F32 48k 2ch) appsink(audio)
//!                                                 → SourceHandle.audio (mixer)
//! ```

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gst::prelude::*;
use parking_lot::Mutex;
use sintonia_core::{FrameSlot, VideoFormat};
use sintonia_mixer::SourceHandle;

use crate::error::{MediaError, MediaResult};
use crate::util::{audio_caps, make, pad_media_type, rgba_caps, sample_to_f32, sample_to_frame};

/// Largura das miniaturas exibidas na lista de entradas.
const THUMB_WIDTH: u32 = 320;
/// Taxa máxima de atualização das miniaturas.
const THUMB_MAX_FPS: i32 = 10;

/// Monta os ramos de vídeo e áudio de uma entrada a partir de um pad de origem
/// (dinâmico, de um decodificador/demuxer, ou estático, de uma fonte ao vivo).
pub(crate) struct Branches {
    pub pipeline: gst::glib::WeakRef<gst::Pipeline>,
    pub format: VideoFormat,
    /// Imagem estática: congela o quadro (imagefreeze).
    pub is_image: bool,
    /// Fonte ao vivo (câmera, placa, NDI, microfone): sem sincronizar com o
    /// relógio e com filas que descartam o excesso, para não acumular atraso.
    pub live: bool,
    pub want_video: bool,
    pub want_audio: bool,
    pub handle: SourceHandle,
    pub thumbnail: Arc<FrameSlot>,
    pub has_video: Arc<AtomicBool>,
    pub has_audio: Arc<AtomicBool>,
    /// Primeiro elemento de cada ramo já montado: se a origem recria os pads
    /// (dispositivo que caiu e voltou), o pad novo é religado ao mesmo ramo.
    pub heads: Mutex<Heads>,
}

#[derive(Default)]
pub(crate) struct Heads {
    video: Option<gst::Element>,
    audio: Option<gst::Element>,
}

impl Branches {
    pub(crate) fn on_pad_added(&self, pad: &gst::Pad) -> MediaResult<()> {
        let Some(pipeline) = self.pipeline.upgrade() else {
            return Ok(());
        };
        let Some(media) = pad_media_type(pad) else {
            return Ok(());
        };
        if media.starts_with("video/") && self.want_video {
            self.attach_video(&pipeline, pad)
        } else if media.starts_with("audio/") && self.want_audio {
            self.attach_audio(&pipeline, pad)
        } else {
            Ok(())
        }
    }

    /// Liga `pad` ao ramo de vídeo (monta na primeira vez, religa depois).
    pub(crate) fn attach_video(&self, pipeline: &gst::Pipeline, pad: &gst::Pad) -> MediaResult<()> {
        let existing = self.heads.lock().video.clone();
        match existing {
            Some(head) => relink(pad, &head),
            None if !self.has_video.swap(true, Ordering::AcqRel) => {
                let head = self.build_video(pipeline, pad)?;
                self.heads.lock().video = Some(head);
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Liga `pad` ao ramo de áudio (monta na primeira vez, religa depois).
    pub(crate) fn attach_audio(&self, pipeline: &gst::Pipeline, pad: &gst::Pad) -> MediaResult<()> {
        let existing = self.heads.lock().audio.clone();
        match existing {
            Some(head) => relink(pad, &head),
            None if !self.has_audio.swap(true, Ordering::AcqRel) => {
                let head = self.build_audio(pipeline, pad)?;
                self.heads.lock().audio = Some(head);
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn build_video(&self, pipeline: &gst::Pipeline, pad: &gst::Pad) -> MediaResult<gst::Element> {
        let (w, h) = (self.format.width, self.format.height);
        let thumb_h = ((THUMB_WIDTH * h / w.max(1)) / 2 * 2).max(2);

        let queue = make("queue")?;
        if self.live {
            queue.set_property("max-size-buffers", 3u32);
            queue.set_property("max-size-time", 0u64);
            queue.set_property("max-size-bytes", 0u32);
            queue.set_property_from_str("leaky", "downstream");
        }
        let freeze = if self.is_image {
            Some(make("imagefreeze")?)
        } else {
            None
        };
        let convert = make("videoconvert")?;
        let scale = make("videoscale")?;
        let caps = make("capsfilter")?;
        caps.set_property("caps", rgba_caps(w, h));
        let tee = make("tee")?;

        // Ramo principal → mixer.
        let main_queue = make("queue")?;
        main_queue.set_property("max-size-buffers", 2u32);
        let main_sink = gst_app::AppSink::builder()
            .caps(&rgba_caps(w, h))
            .sync(!self.live)
            .max_buffers(1)
            .drop(true)
            .build();
        let slot = Arc::clone(&self.handle.video);
        let slot_preroll = Arc::clone(&slot);
        main_sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = sample_to_frame(&sample) {
                        slot.publish(Arc::new(frame));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .new_preroll(move |sink| {
                    let sample = sink.pull_preroll().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = sample_to_frame(&sample) {
                        slot_preroll.publish(Arc::new(frame));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );

        // Ramo de miniatura → lista de entradas da UI.
        let thumb_queue = make("queue")?;
        thumb_queue.set_property("max-size-buffers", 1u32);
        thumb_queue.set_property_from_str("leaky", "downstream");
        let rate = make("videorate")?;
        rate.set_property("drop-only", true);
        rate.set_property("max-rate", THUMB_MAX_FPS);
        let thumb_scale = make("videoscale")?;
        let thumb_sink = gst_app::AppSink::builder()
            .caps(&rgba_caps(THUMB_WIDTH, thumb_h))
            .sync(!self.live)
            .max_buffers(1)
            .drop(true)
            .build();
        let thumb = Arc::clone(&self.thumbnail);
        let thumb_preroll = Arc::clone(&thumb);
        thumb_sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = sample_to_frame(&sample) {
                        thumb.publish(Arc::new(frame));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .new_preroll(move |sink| {
                    let sample = sink.pull_preroll().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = sample_to_frame(&sample) {
                        thumb_preroll.publish(Arc::new(frame));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );

        let main_sink = main_sink.upcast::<gst::Element>();
        let thumb_sink = thumb_sink.upcast::<gst::Element>();

        let mut head: Vec<&gst::Element> = vec![&queue];
        if let Some(f) = &freeze {
            head.push(f);
        }
        head.extend([&convert, &scale, &caps, &tee]);
        let main = [&main_queue, &main_sink];
        let thumbs = [&thumb_queue, &rate, &thumb_scale, &thumb_sink];

        let all: Vec<&gst::Element> = head
            .iter()
            .chain(main.iter())
            .chain(thumbs.iter())
            .copied()
            .collect();
        pipeline.add_many(all.iter().copied())?;
        gst::Element::link_many(head.iter().copied())?;
        gst::Element::link_many([&tee, &main_queue, &main_sink])?;
        gst::Element::link_many([&tee, &thumb_queue, &rate, &thumb_scale, &thumb_sink])?;
        for e in &all {
            e.sync_state_with_parent()?;
        }
        link_pad(pad, &queue)?;
        Ok(queue)
    }

    fn build_audio(&self, pipeline: &gst::Pipeline, pad: &gst::Pad) -> MediaResult<gst::Element> {
        let queue = make("queue")?;
        if self.live {
            queue.set_property_from_str("leaky", "downstream");
        }
        let convert = make("audioconvert")?;
        let resample = make("audioresample")?;
        let sink = gst_app::AppSink::builder()
            .caps(&audio_caps())
            .sync(!self.live)
            .build();
        let ring = self.handle.audio.clone();
        let mut scratch = Vec::new();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if sample_to_f32(&sample, &mut scratch) {
                        ring.lock().push(&scratch);
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        let sink = sink.upcast::<gst::Element>();
        let chain = [&queue, &convert, &resample, &sink];
        pipeline.add_many(chain)?;
        gst::Element::link_many(chain)?;
        for e in chain {
            e.sync_state_with_parent()?;
        }
        link_pad(pad, &queue)?;
        Ok(queue)
    }
}

/// Religa um pad novo ao ramo existente (se o pad de entrada dele ficou solto).
fn relink(pad: &gst::Pad, head: &gst::Element) -> MediaResult<()> {
    let linked = head.static_pad("sink").is_some_and(|p| p.is_linked());
    if linked {
        return Ok(());
    }
    link_pad(pad, head)
}

pub(crate) fn link_pad(pad: &gst::Pad, element: &gst::Element) -> MediaResult<()> {
    let sink_pad = element
        .static_pad("sink")
        .ok_or_else(|| MediaError::Gst("elemento sem pad 'sink'".into()))?;
    pad.link(&sink_pad)
        .map(|_| ())
        .map_err(|e| MediaError::Gst(format!("falha ao ligar pads: {e:?}")))
}
