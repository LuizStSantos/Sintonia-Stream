//! Presets: salvar a produção (entradas, propriedades, Preview/Output, PlayList)
//! num arquivo e abri-la de novo, como o *Save/Open Preset* do vMix.
//!
//! Abrir é lento (câmeras e NDI levam de centenas de ms a segundos): acontece
//! numa thread própria, com as entradas abrindo em paralelo e entrando na lista
//! na ordem do arquivo. A interface acompanha por [`Engine::preset_progress`] e
//! recebe o resultado por [`Engine::take_preset_events`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::InputId;
use sintonia_core::capture::{AudioChoice, CaptureDevice, CaptureRequest, VideoChoice};
use sintonia_core::preset::{
    Preset, PresetAudio, PresetInput, PresetPlaylist, PresetPlaylistItem, PresetProject,
    PresetSource, PresetVideo, find_moved_file, preset_name,
};
use sintonia_media::{CaptureInput, FileInput};

use super::{Engine, EngineError, EngineResult, PreparedCapture};
use crate::overlays::TitleEntry;
use crate::playlist::{Playlist, PlaylistItem, PlaylistOptions};

/// Quanto esperar a lista de dispositivos (e as fontes NDI da rede) aparecer.
const DEVICE_WAIT: Duration = Duration::from_secs(8);
/// Entradas abrindo ao mesmo tempo.
const OPEN_AT_ONCE: usize = 6;

/// Resultado de abrir/salvar um preset, para a interface avisar o operador.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresetEvent {
    /// Preset aberto. `problems`: entradas que não abriram (com o motivo).
    Opened {
        name: String,
        problems: Vec<String>,
    },
    OpenFailed {
        name: String,
        error: String,
    },
    Saved {
        name: String,
    },
    SaveFailed {
        name: String,
        error: String,
    },
}

/// Preset abrindo agora.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetProgress {
    pub name: String,
    /// Entradas prontas / total.
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Default)]
pub(super) struct PresetState {
    loading: Option<PresetProgress>,
    events: Vec<PresetEvent>,
}

/// Uma entrada do preset já aberta, esperando a vez de entrar na lista.
enum Opened {
    File(FileInput, PathBuf),
    Live(CaptureInput, Box<PreparedCapture>),
    Title(TitleEntry, u32),
}

impl Engine {
    /// Cópia da engine para threads de segundo plano: mesma produção, mas não
    /// desliga nada ao sair de cena.
    fn handle(&self) -> Engine {
        Engine {
            inner: Arc::clone(&self.inner),
            event_thread: None,
        }
    }

    /// A produção atual como preset.
    pub fn preset(&self) -> Preset {
        let data = &self.inner.overlays.data;
        let (inputs, ids): (Vec<PresetInput>, Vec<InputId>) = {
            let entries = self.inner.inputs.read();
            let ids: Vec<InputId> = entries.iter().map(|e| e.input.id()).collect();
            let index_of = |id: InputId| ids.iter().position(|i| *i == id);
            let inputs = entries
                .iter()
                .enumerate()
                .map(|(i, e)| {
                    let info = e.input.info(i + 1);
                    let source = match (&e.origin, e.input.as_title()) {
                        (PresetSource::Titulo { model, .. }, Some(t)) => {
                            let f = t.fields(data);
                            PresetSource::Titulo {
                                model: *model,
                                texts: f.typed,
                                bindings: f.bindings,
                            }
                        }
                        (origin, _) => origin.clone(),
                    };
                    PresetInput {
                        title: info.title,
                        source,
                        looping: info.looping,
                        volume: info.volume,
                        muted: info.muted,
                        follow_video: info.audio_follow_video,
                        audio_from: e.audio_from.and_then(index_of),
                        collapsed: e.collapsed,
                        mark_in: info.mark_in.map(|d| d.as_secs_f64()),
                        mark_out: info.mark_out.map(|d| d.as_secs_f64()),
                        category: e.category,
                        look: e.input.look(),
                        gain_db: (info.gain_db * 10.0).round() / 10.0,
                        channels: info.channel_mode,
                        layers_audio: e.layers_audio,
                        click: e.click,
                    }
                })
                .collect();
            (inputs, ids)
        };
        let index_of = |id: Option<InputId>| id.and_then(|id| ids.iter().position(|i| *i == id));
        let mixer = self.inner.mixer.status();
        let selected = self.playlist().selected;
        let playlists = self
            .playlists()
            .into_iter()
            .map(|list| PresetPlaylist {
                name: list.name,
                items: list
                    .items
                    .iter()
                    .filter_map(|it| {
                        Some(PresetPlaylistItem {
                            input: index_of(Some(it.input))?,
                            duration_secs: it.duration_secs,
                            transition: it.transition,
                            from_start: it.from_start,
                        })
                    })
                    .collect(),
                looping: list.options.looping,
                clear_overlays: list.options.clear_overlays,
                manual: list.options.manual,
            })
            .collect();
        let mut preset = Preset {
            inputs,
            preview: index_of(mixer.preview),
            program: index_of(mixer.program),
            playlists,
            playlist_selected: selected,
            project: Some(PresetProject::from_settings(&self.inner.settings.read())),
            automation: Some(self.automation()),
            ..Preset::default()
        };
        preset.normalize();
        preset
    }

    /// Preset em uso (o "Salvar preset" grava nele).
    pub fn current_preset(&self) -> Option<PathBuf> {
        self.inner.settings.read().presets.current.clone()
    }

    /// Salva a produção atual em `path`, em segundo plano. O resultado chega
    /// por [`Engine::take_preset_events`].
    pub fn request_save_preset(&self, path: &Path) {
        let preset = self.preset();
        let name = preset_name(path);
        let path = path.to_owned();
        let engine = self.handle();
        let job_name = name.clone();
        let spawned = thread::Builder::new()
            .name("sintonia-salvar-preset".into())
            .spawn(move || {
                let name = job_name;
                let event = match preset.save(&path) {
                    Ok(()) => {
                        let _ = engine.update_settings(|s| s.presets.touch(&path));
                        PresetEvent::Saved { name }
                    }
                    Err(e) => PresetEvent::SaveFailed {
                        name,
                        error: e.to_string(),
                    },
                };
                engine.inner.preset.lock().events.push(event);
            });
        if let Err(e) = spawned {
            self.inner
                .preset
                .lock()
                .events
                .push(PresetEvent::SaveFailed {
                    name,
                    error: e.to_string(),
                });
        }
    }

    /// Abre o preset `path` em segundo plano: fecha as entradas atuais e abre
    /// as do arquivo. Acompanhe por [`Engine::preset_progress`].
    pub fn request_open_preset(&self, path: &Path) {
        let name = preset_name(path);
        {
            let mut st = self.inner.preset.lock();
            if st.loading.is_some() {
                return;
            }
            st.loading = Some(PresetProgress {
                name: name.clone(),
                done: 0,
                total: 0,
            });
        }
        let path = path.to_owned();
        let engine = self.handle();
        let job_name = name.clone();
        let spawned = thread::Builder::new()
            .name("sintonia-abrir-preset".into())
            .spawn(move || {
                let name = job_name;
                let event = match engine.open_preset(&path) {
                    Ok(problems) => {
                        let _ = engine.update_settings(|s| s.presets.touch(&path));
                        PresetEvent::Opened { name, problems }
                    }
                    Err(e) => PresetEvent::OpenFailed {
                        name,
                        error: e.to_string(),
                    },
                };
                let mut st = engine.inner.preset.lock();
                st.loading = None;
                st.events.push(event);
            });
        if let Err(e) = spawned {
            let mut st = self.inner.preset.lock();
            st.loading = None;
            st.events.push(PresetEvent::OpenFailed {
                name,
                error: e.to_string(),
            });
        }
    }

    /// Começa uma produção vazia (fecha todas as entradas; o próximo "Salvar"
    /// pede um nome).
    pub fn new_production(&self) {
        self.clear_production();
        let _ = self.update_settings(|s| s.presets.current = None);
    }

    /// Preset abrindo agora (nome e quantas entradas já estão prontas).
    pub fn preset_progress(&self) -> Option<PresetProgress> {
        self.inner.preset.lock().loading.clone()
    }

    /// Resultados de abrir/salvar desde a última chamada.
    pub fn take_preset_events(&self) -> Vec<PresetEvent> {
        std::mem::take(&mut self.inner.preset.lock().events)
    }

    fn clear_production(&self) {
        self.set_playlists(Vec::new(), 0);
        let ids: Vec<InputId> = self
            .inner
            .inputs
            .read()
            .iter()
            .map(|e| e.input.id())
            .collect();
        for id in ids {
            self.remove_input_now(id);
        }
    }

    fn set_progress(&self, done: usize, total: usize) {
        if let Some(p) = self.inner.preset.lock().loading.as_mut() {
            p.done = done;
            p.total = total;
        }
    }

    /// Abre o preset (na thread de quem chama). Devolve os problemas de cada
    /// entrada que não abriu; as outras entram normalmente.
    fn open_preset(&self, path: &Path) -> EngineResult<Vec<String>> {
        let preset = Preset::load(path)?;
        let total = preset.inputs.len();
        self.set_progress(0, total);
        self.clear_production();

        // Projeto (formato, transições, saídas...) e automação do preset.
        let mut problems = Vec::new();
        if let Some(project) = &preset.project {
            let mut notes = Vec::new();
            self.update_settings(|s| notes = project.apply_to(s))?;
            problems.extend(notes);
            if project.video != self.inner.format {
                problems.push(format!(
                    "Formato do projeto: {} — vale quando o programa for reiniciado.",
                    project.video.label()
                ));
            }
        }
        if let Some(automation) = &preset.automation {
            self.set_automation(automation.clone())?;
        }

        // Dispositivos: espera a lista (o monitor liga em segundo plano) e, se
        // faltar alguém (NDI aparece aos poucos), dá mais um tempo.
        let needs_devices = preset.inputs.iter().any(|i| uses_device(&i.source));
        if needs_devices {
            self.wait_devices(&preset);
        }

        // Abre em paralelo (algumas por vez, para não afogar a CPU com muitos VTs).
        let format = self.inner.format;
        let models = self.overlay_settings();
        let done = std::sync::atomic::AtomicUsize::new(0);
        let mut opened: Vec<Result<Opened, String>> = Vec::with_capacity(total);
        for chunk in preset.inputs.chunks(OPEN_AT_ONCE) {
            let results: Vec<Result<Opened, String>> = thread::scope(|scope| {
                let jobs: Vec<_> = chunk
                    .iter()
                    .map(|input| {
                        let done = &done;
                        let models = &models;
                        scope.spawn(move || {
                            let r = self.open_one(input, path, format, models);
                            let n = done.fetch_add(1, Ordering::AcqRel) + 1;
                            self.set_progress(n, total);
                            r
                        })
                    })
                    .collect();
                jobs.into_iter()
                    .map(|j| {
                        j.join()
                            .unwrap_or_else(|_| Err("falha inesperada ao abrir".to_owned()))
                    })
                    .collect()
            });
            opened.extend(results);
        }

        if self.inner.stop.load(Ordering::Acquire) {
            return Err(EngineError::Multiple("o programa está fechando".into()));
        }

        // Entram na lista na ordem do arquivo.
        let mut ids: Vec<Option<InputId>> = Vec::with_capacity(total);
        for (n, (input, result)) in preset.inputs.iter().zip(opened).enumerate() {
            let label = if input.title.is_empty() {
                format!("Entrada {}", n + 1)
            } else {
                input.title.clone()
            };
            let registered =
                result.and_then(|o| self.register_opened(o).map_err(|e| e.to_string()));
            match registered {
                Ok(id) => {
                    self.apply_properties(id, input);
                    ids.push(Some(id));
                }
                Err(e) => {
                    tracing::warn!("preset: {label}: {e}");
                    problems.push(format!("{label}: {e}"));
                    ids.push(None);
                }
            }
        }
        let id_at = |i: Option<usize>| i.and_then(|i| ids.get(i).copied().flatten());

        // Áudio de outra entrada (câmera + microfone) e títulos com o som das
        // camadas Entrada.
        for (n, input) in preset.inputs.iter().enumerate() {
            if let (Some(id), Some(from)) = (ids[n], id_at(input.audio_from))
                && let Err(e) = self.set_audio_source(id, Some(from))
            {
                problems.push(format!("{}: áudio: {e}", input.title));
            }
            if let Some(id) = ids[n]
                && input.layers_audio
                && let Err(e) = self.set_layers_audio(id, true)
            {
                problems.push(format!("{}: som das camadas: {e}", input.title));
            }
        }

        // Output e Preview como estavam.
        if let Some(program) = id_at(preset.program) {
            self.inner.mixer.cut_input(program);
        }
        if let Some(preview) = id_at(preset.preview) {
            self.set_preview(Some(preview));
        }

        // PlayLists (só os itens cujas entradas abriram).
        let lists: Vec<Playlist> = preset
            .playlists
            .iter()
            .map(|list| Playlist {
                name: list.name.clone(),
                items: list
                    .items
                    .iter()
                    .filter_map(|it| {
                        Some(PlaylistItem {
                            input: id_at(Some(it.input))?,
                            duration_secs: it.duration_secs,
                            transition: it.transition,
                            from_start: it.from_start,
                        })
                    })
                    .collect(),
                options: PlaylistOptions {
                    looping: list.looping,
                    clear_overlays: list.clear_overlays,
                    manual: list.manual,
                },
            })
            .collect();
        self.set_playlists(lists, preset.playlist_selected);
        Ok(problems)
    }

    fn wait_devices(&self, preset: &Preset) {
        let deadline = Instant::now() + DEVICE_WAIT;
        while Instant::now() < deadline && !self.inner.stop.load(Ordering::Acquire) {
            if self.devices_ready() {
                let devices = self.capture_devices();
                let all_found = preset.inputs.iter().all(|i| {
                    device_refs(&i.source)
                        .iter()
                        .all(|(key, name)| resolve(&devices, key, name).is_some())
                });
                if all_found {
                    return;
                }
            }
            thread::sleep(Duration::from_millis(250));
        }
    }

    /// Abre uma entrada do preset (sem pôr na lista).
    fn open_one(
        &self,
        input: &PresetInput,
        preset_path: &Path,
        format: sintonia_core::VideoFormat,
        models: &sintonia_core::overlay::OverlaySettings,
    ) -> Result<Opened, String> {
        match &input.source {
            PresetSource::Arquivo { path } => {
                let found = find_moved_file(path, preset_path)
                    .ok_or_else(|| format!("arquivo não encontrado ({})", path.display()))?;
                FileInput::open(&found, format)
                    .map(|f| Opened::File(f, found))
                    .map_err(|e| e.to_string())
            }
            PresetSource::AoVivo { video, audio } => {
                let request = self.capture_request(input, video.as_ref(), audio)?;
                let prepared = self.prepare_capture(&request).map_err(|e| e.to_string())?;
                CaptureInput::open(prepared.spec.clone(), format)
                    .map(|c| Opened::Live(c, Box::new(prepared)))
                    .map_err(|e| e.to_string())
            }
            PresetSource::Titulo { model, .. } => {
                let m = models
                    .model(*model)
                    .cloned()
                    .ok_or_else(|| "o modelo de título não existe mais no Composer".to_owned())?;
                TitleEntry::new(
                    format,
                    m,
                    &self.inner.overlays.data,
                    &self.inner.overlays.feeds,
                )
                .map(|t| Opened::Title(t, *model))
                .map_err(|e| e.to_string())
            }
        }
    }

    /// Pedido de captura a partir da receita salva, achando os aparelhos pela
    /// chave ou, se ela mudou, pelo nome.
    fn capture_request(
        &self,
        input: &PresetInput,
        video: Option<&PresetVideo>,
        audio: &PresetAudio,
    ) -> Result<CaptureRequest, String> {
        let devices = self.capture_devices();
        let video = match video {
            None => None,
            Some(PresetVideo::Barras) => Some(VideoChoice::ColorBars),
            Some(PresetVideo::Tela { monitor, cursor }) => Some(VideoChoice::Screen {
                monitor: *monitor,
                cursor: *cursor,
            }),
            Some(PresetVideo::Stream { url }) => Some(VideoChoice::Url(url.clone())),
            Some(PresetVideo::Navegador {
                url,
                largura,
                altura,
                transparente,
            }) => Some(VideoChoice::Browser {
                url: url.clone(),
                width: *largura,
                height: *altura,
                transparent: *transparente,
            }),
            Some(PresetVideo::Ndi {
                name,
                address,
                qualidade,
            }) => Some(VideoChoice::NdiSource {
                name: name.clone(),
                address: address.clone(),
                quality: *qualidade,
            }),
            Some(PresetVideo::Dispositivo {
                key,
                name,
                ndi,
                modo,
                conexao,
                captura,
                qualidade_ndi,
            }) => {
                match resolve(&devices, key, name) {
                    // Câmera com tamanho/fps/formato escolhidos.
                    Some(key) if !captura.is_auto() => Some(VideoChoice::Camera {
                        key,
                        setting: *captura,
                    }),
                    // Blackmagic com formato/conexão escolhidos.
                    Some(key) if !modo.is_empty() || !conexao.is_empty() => {
                        Some(VideoChoice::Blackmagic {
                            key,
                            mode: modo.clone(),
                            connection: conexao.clone(),
                        })
                    }
                    // Fonte NDI da lista na qualidade escolhida.
                    Some(key) if *ndi => Some(VideoChoice::Ndi {
                        key,
                        quality: *qualidade_ndi,
                    }),
                    Some(key) => Some(VideoChoice::Device(key)),
                    // Fonte NDI que ainda não apareceu na lista: pelo nome.
                    None if *ndi => Some(VideoChoice::NdiSource {
                        name: name.trim_end_matches(" (NDI)").to_owned(),
                        address: String::new(),
                        quality: *qualidade_ndi,
                    }),
                    None => return Err(format!("{name} não está conectado")),
                }
            }
        };
        let audio = match audio {
            PresetAudio::Nenhum => AudioChoice::None,
            PresetAudio::Embutido => AudioChoice::Embedded,
            PresetAudio::Tom => AudioChoice::Tone,
            PresetAudio::Dispositivo { key, name } => match resolve(&devices, key, name) {
                Some(key) => AudioChoice::Device(key),
                None => return Err(format!("{name} não está conectado")),
            },
        };
        Ok(CaptureRequest {
            video,
            audio,
            title: Some(input.title.clone()).filter(|t| !t.trim().is_empty()),
        })
    }

    fn register_opened(&self, opened: Opened) -> EngineResult<InputId> {
        match opened {
            Opened::File(f, path) => Ok(self.register_file(f, &path)),
            Opened::Live(c, prepared) => self.register_capture(c, &prepared),
            Opened::Title(t, model) => Ok(self.register_title(t, model)),
        }
    }

    /// Nome, loop, volume, mudo, áudio automático e textos do título.
    fn apply_properties(&self, id: InputId, input: &PresetInput) {
        if !input.title.trim().is_empty() {
            let _ = self.rename_input(id, &input.title);
        }
        if input.looping {
            let _ = self.set_looping(id, true);
        }
        if input.mark_in.is_some() || input.mark_out.is_some() {
            let secs = |s: f64| Duration::try_from_secs_f64(s).ok();
            let _ = self.set_marks(
                id,
                input.mark_in.and_then(secs),
                input.mark_out.and_then(secs),
            );
        }
        let _ = self.set_volume(id, input.volume);
        let _ = self.set_muted(id, input.muted);
        let _ = self.set_audio_gain_db(id, input.gain_db);
        let _ = self.set_channel_mode(id, input.channels);
        let _ = self.set_audio_follow_video(id, input.follow_video);
        self.set_input_collapsed(id, input.collapsed);
        self.set_input_category(id, input.category);
        self.set_input_click(id, input.click);
        if !input.look.is_neutral() {
            let _ = self.set_input_look(id, input.look);
        }
        if let PresetSource::Titulo {
            texts, bindings, ..
        } = &input.source
        {
            if !texts.is_empty() {
                self.set_title_text_now(id, texts.clone());
            }
            for (field, binding) in bindings {
                self.set_title_binding_now(id, field, Some(binding.clone()));
            }
        }
    }
}

/// A entrada usa algum aparelho da lista de dispositivos.
fn uses_device(source: &PresetSource) -> bool {
    !device_refs(source).is_empty()
}

/// (chave, nome) dos aparelhos que a entrada usa. Fontes NDI ficam de fora:
/// sem elas na lista, abrem pelo nome.
fn device_refs(source: &PresetSource) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let PresetSource::AoVivo { video, audio } = source {
        if let Some(PresetVideo::Dispositivo { key, name, ndi, .. }) = video
            && !ndi
        {
            out.push((key.clone(), name.clone()));
        }
        if let PresetAudio::Dispositivo { key, name } = audio {
            out.push((key.clone(), name.clone()));
        }
    }
    out
}

/// Chave atual do aparelho: a mesma, ou a de um com o mesmo nome.
fn resolve(devices: &[CaptureDevice], key: &str, name: &str) -> Option<String> {
    devices
        .iter()
        .find(|d| d.key == key)
        .or_else(|| devices.iter().find(|d| d.name == name))
        .map(|d| d.key.clone())
}
