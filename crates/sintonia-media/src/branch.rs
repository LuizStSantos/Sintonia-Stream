//! Ramos comuns a todas as entradas.
//!
//! ```text
//! origem ─┬─ vídeo: queue (teto de fps, ao vivo) tee
//!         │          ├─ queue [videoconvert deinterlace] (teto de fps) videoconvert
//!         │          │        videoscale caps(RGBA WxH) appsink(video)
//!         │          │        → ajustes (cor/key/posição) → SourceHandle.video
//!         │          ├─ queue videoconvert appsink(YUV de origem: NV12/I420/UYVY/YUY2)
//!         │          │        → ajustes anotados → SourceHandle.video
//!         │          │          (a placa converte, encaixa, ajusta e desentrelaça:
//!         │          │          um campo agora, o outro meio quadro depois)
//!         │          └─ queue videorate(10fps) videoscale [videoconvert deinterlace
//!         │                   videorate(10fps)] videoconvert caps(RGBA 320xN)
//!         │                   appsink(thumb) → ajustes → miniatura
//!         └─ áudio: queue audioconvert audioresample caps(F32 48k 2ch) appsink(audio)
//!                                                 → SourceHandle.audio (mixer)
//! ```
//!
//! Cada quadro de vídeo segue por um só dos dois ramos principais (sondas no
//! `tee`): no YUV de origem quando o mixer desenha na placa, o formato é um
//! dos quatro e ninguém pediu o RGBA dela nos últimos 2 s (janela da entrada,
//! MultiCorder, camada Entrada do Composer); senão em RGBA, como sempre. Nas
//! mesmas condições os ajustes de imagem não são desenhados aqui: o quadro
//! (YUV ou RGBA) sai cru com eles anotados e a placa aplica. Imagem estática
//! converte uma vez só antes do `tee` (`videoconvert videoscale caps(RGBA
//! WxH) [videobox] imagefreeze`) e não tem o ramo YUV.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gst::prelude::*;
use parking_lot::Mutex;
use sintonia_core::{FrameSlot, VideoFormat, VideoFrame};
use sintonia_mixer::SourceHandle;

use crate::error::{MediaError, MediaResult};
use crate::fields::SecondField;
use crate::util::{
    audio_caps, interlace_supported, make, pad_media_type, rgba_caps, sample_to_f32,
    sample_to_frame, sample_to_yuv, source_yuv_caps,
};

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
    /// Caps do vídeo que entra no ramo (já decodificado): tamanho e fps reais.
    pub(crate) fn video_caps(&self) -> Option<gst::Caps> {
        let head = self.heads.lock().video.clone()?;
        head.static_pad("sink")?.current_caps()
    }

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
        // Desentrelaçar (1080i de placa de captura, arquivo entrelaçado) só
        // onde vira RGBA no processador: no ramo principal (um quadro por
        // campo, como sempre) e na miniatura, já reduzida (o `videoscale`
        // mantém os campos separados). O ramo YUV leva o quadro inteiro e a
        // placa desentrelaça.
        let deinterlace = self.deinterlacer();
        let thumb_deinterlace = self.deinterlacer();
        let convert = make("videoconvert")?;
        let scale = make("videoscale")?;
        let caps = make("capsfilter")?;
        caps.set_property("caps", rgba_caps(w, h));
        // Imagem menor ou com outra proporção: as bordas ficam transparentes
        // (não pretas), para um PNG de logo poder ir para uma camada de overlay.
        let boxed = match self.is_image.then(|| image_fit(pad, w, h)).flatten() {
            Some(fit) => {
                scale.set_property("add-borders", false);
                caps.set_property("caps", rgba_caps(fit.width, fit.height));
                let videobox = make("videobox")?;
                videobox.set_property("left", -fit.left);
                videobox.set_property("right", -fit.right);
                videobox.set_property("top", -fit.top);
                videobox.set_property("bottom", -fit.bottom);
                videobox.set_property("border-alpha", 0.0f64);
                let full = make("capsfilter")?;
                full.set_property("caps", rgba_caps(w, h));
                Some((videobox, full))
            }
            None => None,
        };
        let tee = make("tee")?;
        // Vídeo divide antes de converter: cada quadro vira RGBA aqui ou segue
        // no YUV de origem para a placa. Imagem converte uma vez antes.
        let split = !self.is_image;

        // Ramo principal → mixer.
        // Dois quadros, não um: com um só, pausar logo depois de tocar às vezes
        // não completava o preroll (teste `video_on_overlay_channel_plays_and_pauses_by_itself`).
        let main_queue = make("queue")?;
        main_queue.set_property("max-size-buffers", 2u32);
        // Dividido, um dos dois ramos fica sem quadro: nenhum deles segura o
        // preroll (quem segura é a miniatura, que recebe todos).
        let main_sink = gst_app::AppSink::builder()
            .caps(&rgba_caps(w, h))
            .sync(!self.live)
            .async_(!split)
            .max_buffers(1)
            .drop(true)
            .build();
        // Os ajustes da entrada (cor, key, posição) são aplicados aqui, na
        // thread do GStreamer — nunca na do mixer — ou, com o mixer na placa,
        // ficam anotados no quadro e a placa aplica.
        let handle = self.handle.clone();
        let handle_preroll = self.handle.clone();
        main_sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = sample_to_frame(&sample) {
                        publish_main(&handle, frame);
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .new_preroll(move |sink| {
                    let sample = sink.pull_preroll().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = sample_to_frame(&sample) {
                        publish_main(&handle_preroll, frame);
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );

        let yuv = if split {
            Some(self.yuv_branch((w, h))?)
        } else {
            None
        };

        // Ramo de miniatura → lista de entradas da UI.
        let thumb_queue = make("queue")?;
        thumb_queue.set_property("max-size-buffers", 1u32);
        thumb_queue.set_property_from_str("leaky", "downstream");
        let rate = make("videorate")?;
        rate.set_property("drop-only", true);
        rate.set_property("max-rate", THUMB_MAX_FPS);
        let thumb_scale = make("videoscale")?;
        // Desentrelaçada, a miniatura sai um quadro por campo: de novo no teto.
        let thumb_rate = match &thumb_deinterlace {
            Some(_) => {
                let again = make("videorate")?;
                again.set_property("drop-only", true);
                again.set_property("max-rate", THUMB_MAX_FPS);
                Some(again)
            }
            None => None,
        };
        // Dividido, a miniatura chega no formato de origem: reduz e converte.
        let thumb_convert = if split {
            Some(make("videoconvert")?)
        } else {
            None
        };
        let thumb_sink = gst_app::AppSink::builder()
            .caps(&rgba_caps(THUMB_WIDTH, thumb_h))
            .sync(!self.live)
            .max_buffers(1)
            .drop(true)
            .build();
        let thumb = Arc::clone(&self.thumbnail);
        let thumb_preroll = Arc::clone(&thumb);
        let look = Arc::clone(&self.handle.look);
        let look_preroll = Arc::clone(&look);
        thumb_sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = sample_to_frame(&sample) {
                        thumb.publish(look.thumb_frame(frame));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .new_preroll(move |sink| {
                    let sample = sink.pull_preroll().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = sample_to_frame(&sample) {
                        thumb_preroll.publish(look_preroll.thumb_frame(frame));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );

        let main_sink = main_sink.upcast::<gst::Element>();
        let thumb_sink = thumb_sink.upcast::<gst::Element>();

        let mut head: Vec<&gst::Element> = vec![&queue];
        let mut main: Vec<&gst::Element> = vec![&tee, &main_queue];
        if let Some((pre, d)) = &deinterlace {
            main.extend([pre, d]);
        }
        let rgba = [&convert, &scale, &caps];
        if split {
            main.extend(rgba);
        } else {
            head.extend(rgba);
        }
        main.push(&main_sink);
        if let Some((videobox, full)) = &boxed {
            head.extend([videobox, full]);
        }
        // Imagem: converte uma vez só e repete o mesmo quadro RGBA (os
        // repetidos dividem a memória, sem cópia).
        if let Some(f) = &freeze {
            head.push(f);
        }
        head.push(&tee);
        let mut thumbs: Vec<&gst::Element> = vec![&tee, &thumb_queue, &rate, &thumb_scale];
        if let (Some((pre, d)), Some(again)) = (&thumb_deinterlace, &thumb_rate) {
            thumbs.extend([pre, d, again]);
        }
        thumbs.extend(&thumb_convert);
        thumbs.push(&thumb_sink);
        let mut yuv_chain: Vec<&gst::Element> = Vec::new();
        if let Some((q, c, s)) = &yuv {
            yuv_chain.extend([&tee, q, c, s]);
        }

        let all: Vec<&gst::Element> = head
            .iter()
            .chain(main.iter().skip(1))
            .chain(thumbs.iter().skip(1))
            .chain(yuv_chain.iter().skip(1))
            .copied()
            .collect();
        pipeline.add_many(all.iter().copied())?;
        gst::Element::link_many(head.iter().copied())?;
        gst::Element::link_many(main.iter().copied())?;
        gst::Element::link_many(thumbs.iter().copied())?;
        if !yuv_chain.is_empty() {
            gst::Element::link_many(yuv_chain.iter().copied())?;
        }
        if let Some((yuv_queue, _, _)) = &yuv {
            self.route(&tee, &main_queue, yuv_queue);
        }
        // Ao vivo, nunca mais quadros que o projeto: câmera/NDI a 60p num
        // projeto 30p converteria para RGBA o dobro de quadros, e o mixer só
        // usa metade. Corta antes do `tee` (antes da conversão, que é a parte
        // cara) e, no ramo principal, depois de desentrelaçar (1080i vira um
        // quadro por campo). Arquivos tocam no próprio ritmo.
        if self.live && !self.is_image {
            self.cap_rate(&queue);
            if let Some((_, d)) = &deinterlace {
                self.cap_rate(d);
            }
        }
        for e in &all {
            e.sync_state_with_parent()?;
        }
        link_pad(pad, &queue)?;
        Ok(queue)
    }

    /// `videoconvert deinterlace`, ou nada para imagem ou sem o plugin. Em
    /// "auto" o vídeo progressivo passa direto, sem custo; o `videoconvert` só
    /// entrega um formato que o `deinterlace` aceita (em geral passa direto
    /// também). Sempre os dois campos (`fields=all`, o padrão): com um campo
    /// só, o `deinterlace` espera o quadro seguinte para soltar o primeiro, e
    /// a miniatura, que segura o preroll, recebe poucos quadros até lá — a
    /// entrada não abria.
    fn deinterlacer(&self) -> Option<(gst::Element, gst::Element)> {
        if self.is_image {
            return None;
        }
        let (pre, d) = (make("videoconvert").ok()?, make("deinterlace").ok()?);
        d.set_property_from_str("mode", "auto");
        Some((pre, d))
    }

    /// Teto de fps do projeto na saída de `element` (ver [`RateCap`]).
    fn cap_rate(&self, element: &gst::Element) {
        let Some(src) = element.static_pad("src") else {
            return;
        };
        let cap = Mutex::new(RateCap::new(self.format.frame_duration()));
        src.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
            let pts = info.buffer().and_then(|b| b.pts()).map(Duration::from);
            if cap.lock().admit(pts, Instant::now()) {
                gst::PadProbeReturn::Ok
            } else {
                gst::PadProbeReturn::Drop
            }
        });
    }

    /// Ramo do YUV de origem: `queue videoconvert appsink`. O `videoconvert`
    /// só passa adiante (os quatro formatos); está ali para as caps sempre
    /// fecharem, mesmo quando a origem é outra coisa e o ramo nunca recebe
    /// quadro.
    fn yuv_branch(
        &self,
        canvas: (u32, u32),
    ) -> MediaResult<(gst::Element, gst::Element, gst::Element)> {
        let queue = make("queue")?;
        queue.set_property("max-size-buffers", 2u32);
        let convert = make("videoconvert")?;
        let sink = gst_app::AppSink::builder()
            .caps(&source_yuv_caps())
            .sync(!self.live)
            .async_(false)
            .max_buffers(1)
            .drop(true)
            .build();
        let handle = self.handle.clone();
        let handle_preroll = self.handle.clone();
        // Entrelaçado: o primeiro campo agora, o segundo meio quadro depois.
        // Parado (preroll), só o primeiro.
        let mut second = SecondField::new(self.handle.clone());
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(yuv) = sample_to_yuv(&sample, canvas) {
                        let next = yuv.second.map(|(field, after)| {
                            (yuv.source.clone().with_field(Some(field)), after)
                        });
                        publish_main(&handle, VideoFrame::from_yuv(yuv.source));
                        match next {
                            Some((source, after)) => {
                                second.schedule(handle.video.seq(), source, after);
                            }
                            None => second.cancel(),
                        }
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .new_preroll(move |sink| {
                    let sample = sink.pull_preroll().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(yuv) = sample_to_yuv(&sample, canvas) {
                        publish_main(&handle_preroll, VideoFrame::from_yuv(yuv.source));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        Ok((queue, convert, sink.upcast()))
    }

    /// Decide, quadro a quadro, por qual ramo principal ele segue. A sonda do
    /// `tee` decide e as das filas obedecem: tudo na mesma thread, antes de o
    /// `tee` empurrar o quadro para os ramos, então nenhum quadro some e
    /// nenhum vai pelos dois.
    fn route(&self, tee: &gst::Element, rgba_queue: &gst::Element, yuv_queue: &gst::Element) {
        let native = Arc::new(AtomicBool::new(false));
        let to_yuv = Arc::new(AtomicBool::new(false));
        if let Some(pad) = tee.static_pad("sink") {
            let handle = self.handle.clone();
            let native = Arc::clone(&native);
            let to_yuv = Arc::clone(&to_yuv);
            pad.add_probe(
                gst::PadProbeType::BUFFER
                    | gst::PadProbeType::BUFFER_LIST
                    | gst::PadProbeType::EVENT_DOWNSTREAM,
                move |_, info| {
                    match &info.data {
                        Some(gst::PadProbeData::Event(event)) => {
                            if let gst::EventView::Caps(caps) = event.view() {
                                native.store(is_source_yuv(caps.caps()), Ordering::Release);
                            }
                        }
                        Some(_) => {
                            let yuv = native.load(Ordering::Acquire) && for_gpu(&handle);
                            to_yuv.store(yuv, Ordering::Release);
                        }
                        None => {}
                    }
                    gst::PadProbeReturn::Ok
                },
            );
        }
        // Na saída do `tee` (não na entrada da fila): descartar na entrada de
        // um elemento faz o GStreamer soltar de novo o quadro que o
        // gstreamer-rs já soltou ("gst_mini_object_unref: assertion").
        for (queue, wanted) in [(rgba_queue, false), (yuv_queue, true)] {
            let Some(pad) = queue.static_pad("sink").and_then(|p| p.peer()) else {
                continue;
            };
            let to_yuv = Arc::clone(&to_yuv);
            pad.add_probe(
                gst::PadProbeType::BUFFER | gst::PadProbeType::BUFFER_LIST,
                move |_, _| {
                    if to_yuv.load(Ordering::Acquire) == wanted {
                        gst::PadProbeReturn::Ok
                    } else {
                        gst::PadProbeReturn::Drop
                    }
                },
            );
        }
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

/// O mixer está na placa e ninguém pediu o RGBA desta entrada há pouco: o
/// quadro vai cru (YUV de origem, ajustes por aplicar) e a placa faz a conta.
pub(crate) fn for_gpu(handle: &SourceHandle) -> bool {
    handle.mixer_on_gpu()
        && !handle
            .video
            .rgba_wanted_within(sintonia_core::frame::RGBA_HOLD)
}

/// Publica um quadro do ramo principal, com os ajustes da entrada aplicados
/// aqui ou anotados para a placa.
fn publish_main(handle: &SourceHandle, frame: VideoFrame) {
    let gpu = for_gpu(handle);
    handle.video.publish(handle.look.main_frame(frame, gpu));
}

/// As caps são de um YUV que a placa converte (e desentrelaça) sozinha.
fn is_source_yuv(caps: &gst::CapsRef) -> bool {
    caps.structure(0)
        .and_then(|s| s.get::<&str>("format").ok())
        .and_then(sintonia_core::source_yuv::SourceLayout::from_gst)
        .is_some()
        && interlace_supported(caps)
}

/// Encaixe de uma imagem no quadro: tamanho escalado e bordas (pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ImageFit {
    width: u32,
    height: u32,
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

/// Teto de quadros de uma entrada ao vivo: só passa um quadro se ele vem
/// pelo menos 3/4 de quadro do projeto depois do último que passou, contando
/// pelo tempo do quadro **ou** pelo relógio de quando chegou (o que deixar
/// passar). 60p num projeto 30p fica com um sim, um não; 29,97 ou 30 passam
/// inteiros.
///
/// Não é o `videorate` de propósito: ele só olha o tempo do quadro, e quando a
/// fonte volta o tempo (o NDI faz isso ao reacertar o relógio, "slope …
/// resetting") ele joga fora **todos** os quadros até o tempo alcançar — a
/// imagem congelava segundos e voltava. Aqui o tempo voltando (ou parado)
/// recomeça a conta, e o relógio de chegada segura um tempo que anda devagar.
struct RateCap {
    min_gap: Duration,
    /// Tempo do quadro e hora de chegada do último que passou.
    last: Option<(Option<Duration>, Instant)>,
}

impl RateCap {
    fn new(frame: Duration) -> Self {
        Self {
            min_gap: frame * 3 / 4,
            last: None,
        }
    }

    /// `true` = o quadro passa (e vira o último).
    fn admit(&mut self, pts: Option<Duration>, now: Instant) -> bool {
        let pass = match self.last {
            None => true,
            Some((last_pts, last_at)) => {
                let by_arrival = now.saturating_duration_since(last_at) >= self.min_gap;
                let by_pts = match (pts, last_pts) {
                    (Some(p), Some(l)) => p <= l || p - l >= self.min_gap,
                    _ => false,
                };
                by_arrival || by_pts
            }
        };
        if pass {
            self.last = Some((pts, now));
        }
        pass
    }
}

/// Calcula o encaixe da imagem do `pad` em `w`×`h` mantendo a proporção.
/// `None` se a imagem já tem a proporção do quadro ou se as caps não dizem o tamanho.
fn image_fit(pad: &gst::Pad, w: u32, h: u32) -> Option<ImageFit> {
    let caps = pad.current_caps()?;
    let info = gst_video::VideoInfo::from_caps(&caps).ok()?;
    let par = info.par();
    let (num, den) = (par.numer().max(1) as u64, par.denom().max(1) as u64);
    let display_w = u64::from(info.width()) * num / den;
    fit_inside(display_w as u32, info.height(), w, h)
}

fn fit_inside(src_w: u32, src_h: u32, w: u32, h: u32) -> Option<ImageFit> {
    if src_w == 0 || src_h == 0 || w == 0 || h == 0 {
        return None;
    }
    let (sw, sh, w64, h64) = (
        u64::from(src_w),
        u64::from(src_h),
        u64::from(w),
        u64::from(h),
    );
    // Mesma proporção (até 1 pixel de diferença): escala direto, sem bordas.
    let (fw, fh) = if sw * h64 > w64 * sh {
        (w64, (w64 * sh / sw / 2 * 2).max(2))
    } else {
        ((h64 * sw / sh / 2 * 2).max(2), h64)
    };
    if w64 - fw.min(w64) < 2 && h64 - fh.min(h64) < 2 {
        return None;
    }
    let (fw, fh) = (fw as u32, fh as u32);
    let left = ((w - fw) / 2) as i32;
    let top = ((h - fh) / 2) as i32;
    Some(ImageFit {
        width: fw,
        height: fh,
        left,
        right: (w - fw) as i32 - left,
        top,
        bottom: (h - fh) as i32 - top,
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Quantos de `n` quadros passam, com o tempo de cada um em `pts(i)` e a
    /// chegada em `arrival(i)` (ms).
    fn passed(
        project: VideoFormat,
        n: u64,
        pts: impl Fn(u64) -> Option<f64>,
        arrival: impl Fn(u64) -> f64,
    ) -> Vec<u64> {
        let t0 = Instant::now();
        let mut cap = RateCap::new(project.frame_duration());
        (0..n)
            .filter(|&i| {
                let at = t0 + Duration::from_secs_f64(arrival(i) / 1000.0);
                cap.admit(pts(i).map(|ms| Duration::from_secs_f64(ms / 1000.0)), at)
            })
            .collect()
    }

    #[test]
    fn live_inputs_never_exceed_the_project_rate() {
        let p30 = VideoFormat::new(1920, 1080, 30, 1);
        let p2997 = VideoFormat::new(1920, 1080, 30000, 1001);
        let at = |fps: f64| move |i: u64| i as f64 * 1000.0 / fps;
        let pts = |fps: f64| move |i: u64| Some(i as f64 * 1000.0 / fps);
        // 60p num projeto 30p: um sim, um não.
        assert_eq!(passed(p30, 60, pts(60.0), at(60.0)).len(), 30);
        // 30 e 29,97 passam inteiros, nos dois projetos.
        assert_eq!(passed(p30, 60, pts(29.97), at(29.97)).len(), 60);
        assert_eq!(passed(p2997, 60, pts(30.0), at(30.0)).len(), 60);
        // 1080i desentrelaçado: os dois campos chegam juntos, fica um.
        let fields = passed(p2997, 60, pts(59.94), |i| (i / 2) as f64 * 33.37);
        assert_eq!(fields.len(), 30);
        // Chegando aos trancos (rede): o tempo do quadro deixa passar todos.
        assert_eq!(
            passed(p30, 30, pts(30.0), |i| (i / 5) as f64 * 166.0).len(),
            30
        );
        // Sem tempo nos quadros: vale a chegada.
        assert_eq!(passed(p30, 60, |_| None, at(60.0)).len(), 30);
    }

    /// O NDI reacertando o relógio (tempo volta 2 s): a imagem não congela.
    #[test]
    fn source_clock_going_back_does_not_freeze_the_picture() {
        let p30 = VideoFormat::new(1920, 1080, 30, 1);
        let back = |i: u64| {
            let ms = i as f64 * 1000.0 / 30.0;
            Some(if i >= 30 {
                ms - 2000.0 + 10_000.0
            } else {
                ms + 10_000.0
            })
        };
        assert_eq!(
            passed(p30, 90, back, |i| i as f64 * 1000.0 / 30.0).len(),
            90
        );
        // Tempo andando devagar demais (relógio da fonte errado): a chegada segura.
        let slow = |i: u64| Some(i as f64 * 10.0);
        assert_eq!(
            passed(p30, 60, slow, |i| i as f64 * 1000.0 / 30.0).len(),
            60
        );
        // Tempo parado (todos iguais): não trava.
        assert_eq!(
            passed(p30, 30, |_| Some(5.0), |i| i as f64 * 33.3).len(),
            30
        );
    }

    #[test]
    fn image_fit_keeps_aspect_with_borders() {
        // Logo quadrado num quadro 16:9: barras dos lados.
        let fit = fit_inside(500, 500, 1920, 1080).expect("encaixe");
        assert_eq!((fit.width, fit.height), (1080, 1080));
        assert_eq!((fit.left, fit.right, fit.top, fit.bottom), (420, 420, 0, 0));
        // Imagem larga: barras em cima e embaixo.
        let fit = fit_inside(400, 100, 1920, 1080).expect("encaixe");
        assert_eq!((fit.width, fit.height), (1920, 480));
        assert_eq!(fit.top + fit.bottom + 480, 1080);
        // Mesma proporção: nada a fazer.
        assert!(fit_inside(1280, 720, 1920, 1080).is_none());
    }
}
