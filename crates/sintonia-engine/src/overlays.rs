//! Títulos (entradas feitas com modelos do Composer), as fontes de dados que os
//! preenchem e o que acontece nas camadas de overlay quando um título entra/sai.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use sintonia_core::audio::{AudioControls, AudioRing};
use sintonia_core::overlay::{FieldBinding, OverlayModel, title_values};
use sintonia_core::state::{InputInfo, InputKind, PlaybackState};
use sintonia_core::{FrameSlot, InputId, VideoFormat, VideoFrame};
use sintonia_mixer::SourceHandle;
use sintonia_overlay::{DataHub, InputFeeds, StillRenderer, TitleInput};

/// Uma entrada do tipo Título.
pub(crate) struct TitleEntry {
    id: InputId,
    title: String,
    input: TitleInput,
    handle: SourceHandle,
    /// Texto digitado de cada campo (usado quando o campo não está ligado a uma fonte).
    typed: BTreeMap<String, String>,
    /// Campos ligados a uma coluna de fonte de dados.
    bindings: BTreeMap<String, FieldBinding>,
}

/// O que o Editor de título mostra de uma entrada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleFields {
    pub model_id: u32,
    pub model_name: String,
    /// Campos `{nome}` do modelo, na ordem.
    pub fields: Vec<String>,
    pub typed: BTreeMap<String, String>,
    pub bindings: BTreeMap<String, FieldBinding>,
    /// O que está sendo mostrado agora em cada campo.
    pub values: HashMap<String, String>,
}

/// Texto inicial de um campo: o próprio nome com a primeira letra maiúscula.
fn placeholder(field: &str) -> String {
    let mut c = field.chars();
    match c.next() {
        Some(first) => first
            .to_uppercase()
            .chain(c)
            .collect::<String>()
            .replace('_', " "),
        None => String::new(),
    }
}

impl TitleEntry {
    pub(crate) fn new(
        format: VideoFormat,
        model: OverlayModel,
        data: &DataHub,
        feeds: &Arc<InputFeeds>,
    ) -> std::io::Result<Self> {
        let typed: BTreeMap<String, String> = model
            .fields()
            .into_iter()
            .map(|f| {
                let v = placeholder(&f);
                (f, v)
            })
            .collect();
        let bindings = BTreeMap::new();
        let values = title_values(&model.fields(), &typed, &bindings, |id| data.selected(id));
        let title = model.name.clone();
        let input = TitleInput::start(format, model, values, Arc::clone(feeds))?;
        let handle = SourceHandle {
            video: input.slot(),
            audio: AudioRing::shared(),
            controls: AudioControls::shared(),
            look: Default::default(),
            on_gpu: Default::default(),
        };
        // Título não tem som: nada a misturar no master.
        handle.controls.set_follow_video(true);
        Ok(Self {
            id: InputId::next(),
            title,
            input,
            handle,
            typed,
            bindings,
        })
    }

    pub(crate) fn id(&self) -> InputId {
        self.id
    }

    pub(crate) fn input(&self) -> &TitleInput {
        &self.input
    }

    pub(crate) fn set_title(&mut self, title: &str) {
        title.clone_into(&mut self.title);
    }

    pub(crate) fn source_handle(&self) -> SourceHandle {
        self.handle.clone()
    }

    pub(crate) fn thumbnail(&self) -> Option<(u64, Arc<VideoFrame>)> {
        self.input.thumbnail()
    }

    pub(crate) fn info(&self, number: usize) -> InputInfo {
        InputInfo {
            id: self.id,
            number,
            title: self.title.clone(),
            path: Default::default(),
            kind: InputKind::Title,
            state: PlaybackState::Playing,
            position: None,
            duration: None,
            looping: false,
            has_audio: false,
            has_video: true,
            volume: 1.0,
            gain_db: 0.0,
            channel_mode: Default::default(),
            muted: false,
            audio_follow_video: true,
            levels: [0.0, 0.0],
            device: Some(format!("Modelo: {}", self.input.model().name)),
            audio_from: None,
            audio_users: Vec::new(),
            layers_audio: false,
            collapsed: false,
            mark_in: None,
            mark_out: None,
            category: None,
            click: sintonia_core::transition::ClickAction::Preview,
        }
    }

    pub(crate) fn fields(&self, data: &DataHub) -> TitleFields {
        let model = self.input.model();
        let fields = model.fields();
        TitleFields {
            model_id: model.id,
            model_name: model.name,
            values: title_values(&fields, &self.typed, &self.bindings, |id| data.selected(id)),
            fields,
            typed: self.typed.clone(),
            bindings: self.bindings.clone(),
        }
    }

    /// Recalcula os textos (fonte de dados mudou, digitou algo, trocou o modelo).
    pub(crate) fn refresh(&self, data: &DataHub) {
        let fields = self.input.model().fields();
        let values = title_values(&fields, &self.typed, &self.bindings, |id| data.selected(id));
        self.input.set_values(values);
    }

    pub(crate) fn set_typed(&mut self, typed: BTreeMap<String, String>, data: &DataHub) {
        self.typed = typed;
        self.refresh(data);
    }

    pub(crate) fn set_binding(
        &mut self,
        field: &str,
        binding: Option<FieldBinding>,
        data: &DataHub,
    ) {
        match binding {
            Some(mut b) => {
                // Os campos do título ligados à mesma fonte mostram o mesmo
                // registro: o campo novo entra na linha fixa dos outros.
                if b.row.is_none() {
                    b.row = self
                        .bindings
                        .iter()
                        .filter(|(f, o)| f.as_str() != field && o.source == b.source)
                        .find_map(|(_, o)| o.row);
                }
                self.bindings.insert(field.to_owned(), b);
            }
            None => {
                self.bindings.remove(field);
            }
        }
        self.refresh(data);
    }

    /// Prende (`Some`) os campos ligados à fonte `source` numa linha, ou volta
    /// a acompanhar a linha atual da fonte (`None`).
    pub(crate) fn set_source_row(&mut self, source: u32, row: Option<usize>, data: &DataHub) {
        for b in self.bindings.values_mut().filter(|b| b.source == source) {
            b.row = row;
        }
        self.refresh(data);
    }

    /// Título novo: os campos que o modelo já liga a uma fonte de dados (no
    /// Composer) começam ligados assim.
    pub(crate) fn use_model_bindings(&mut self, data: &DataHub) {
        let model = self.input.model();
        let fields = model.fields();
        for (field, b) in model.bindings {
            if fields.contains(&field) {
                self.bindings.insert(field, b);
            }
        }
        self.refresh(data);
    }

    /// O modelo foi alterado no Composer: campos novos ganham texto inicial.
    pub(crate) fn update_model(&mut self, model: OverlayModel, data: &DataHub) {
        for f in model.fields() {
            let v = placeholder(&f);
            self.typed.entry(f).or_insert(v);
        }
        self.input.set_model(model);
        self.refresh(data);
    }

    pub(crate) fn model_id(&self) -> u32 {
        self.input.model().id
    }
}

/// Ação adiada de um título numa camada (esperando a animação de saída).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Pending {
    /// A animação de saída acabou: tira da camada (com o efeito dela).
    Out { channel: usize, input: InputId },
    /// A camada esvaziou: o título volta a aparecer parado (miniatura, Preview).
    Show { input: InputId },
}

/// Estado de overlays da engine.
pub(crate) struct Overlays {
    pub(crate) data: DataHub,
    /// Vídeo de cada entrada, pelo número, para as camadas Entrada dos modelos.
    pub(crate) feeds: Arc<InputFeeds>,
    composer: Option<StillRenderer>,
    pub(crate) pending: Mutex<Vec<(Instant, Pending)>>,
    /// Versão das fontes de dados já aplicada aos títulos.
    pub(crate) data_seen: AtomicU64,
    /// Uma rotina de overlays por vez (UI e supervisor chamam).
    pub(crate) tick: Mutex<()>,
}

impl Overlays {
    pub(crate) fn new(format: VideoFormat) -> Self {
        let feeds = InputFeeds::new();
        // A lista das fontes do computador fica pronta antes de abrir o Composer.
        sintonia_overlay::scan_system_fonts();
        Self {
            data: DataHub::start(),
            composer: StillRenderer::start(format.width, format.height, Arc::clone(&feeds))
                .map_err(|e| tracing::warn!("tela do Composer indisponível: {e}"))
                .ok(),
            feeds,
            pending: Mutex::new(Vec::new()),
            data_seen: AtomicU64::new(u64::MAX),
            tick: Mutex::new(()),
        }
    }

    pub(crate) fn schedule(&self, after: Duration, action: Pending) {
        self.pending.lock().push((Instant::now() + after, action));
    }

    /// A camada `channel` está esperando a animação de saída de um título.
    pub(crate) fn out_pending(&self, channel: usize) -> bool {
        self.pending
            .lock()
            .iter()
            .any(|(_, p)| matches!(p, Pending::Out { channel: c, .. } if *c == channel))
    }

    /// Ações cujo horário chegou.
    pub(crate) fn due(&self) -> Vec<Pending> {
        let now = Instant::now();
        let mut pending = self.pending.lock();
        let (due, keep): (Vec<_>, Vec<_>) = pending.drain(..).partition(|(at, _)| *at <= now);
        *pending = keep;
        due.into_iter().map(|(_, a)| a).collect()
    }

    /// A versão das fontes mudou desde a última vez (os títulos precisam recalcular).
    pub(crate) fn data_changed(&self) -> bool {
        let v = self.data.version();
        self.data_seen.swap(v, Ordering::AcqRel) != v
    }

    pub(crate) fn composer_render(&self, model: OverlayModel, values: HashMap<String, String>) {
        if let Some(still) = &self.composer {
            still.request(model, values);
        }
    }

    pub(crate) fn composer(&self) -> Option<&StillRenderer> {
        self.composer.as_ref()
    }

    pub(crate) fn composer_slot(&self) -> Option<Arc<FrameSlot>> {
        self.composer.as_ref().map(StillRenderer::slot)
    }
}

#[cfg(test)]
mod tests {
    use super::placeholder;

    #[test]
    fn placeholder_text() {
        assert_eq!(placeholder("nome"), "Nome");
        assert_eq!(placeholder("cargo_atual"), "Cargo atual");
        assert_eq!(placeholder(""), "");
    }
}
