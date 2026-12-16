//! Automação: vigia horários e acontecimentos (entrada no Output, vídeo que
//! terminou, transmissão/gravação começou ou parou) e executa as ações das
//! regras "quando X, faça Y".
//!
//! A vigia roda na thread `sintonia-automation` (a mesma dos eventos do
//! mixer). Cada disparo executa os passos da regra numa thread própria, com as
//! esperas entre eles, para nunca atrasar a vigia nem a interface.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, Utc};
use sintonia_core::InputId;
use sintonia_core::automation::{
    Action, AutomationRule, AutomationSettings, HttpMethod, RecordingOrigin, TakeMode,
    TelaCheiaMostra, Trigger, describe_next_in, safe_url,
};
use sintonia_core::state::PlaybackState;
use sintonia_mixer::MixerEvent;

use super::{Engine, EngineError, EngineResult, Inner};

/// Saltos de relógio maiores que isto (PC hibernou, horário acertado) não
/// disparam o que ficou para trás.
const MAX_CLOCK_GAP: Duration = Duration::from_secs(120);
/// Quanto o registro guarda.
const LOG_MAX: usize = 40;
/// Intervalo das checagens por amostragem (vídeo terminou, transmissão, gravação).
const POLL_EVERY: Duration = Duration::from_millis(250);

/// Uma linha do registro da automação.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationLogEntry {
    /// "19:00:03".
    pub time: String,
    pub rule: String,
    pub text: String,
    pub ok: bool,
}

/// Pedido para a Tela cheia (que mora na interface): mostrar algo ou fechar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenRequest {
    Output,
    Preview,
    MultiView,
    Vertical,
    Input(InputId),
    Close,
}

/// Estado da automação para a interface.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AutomationStatus {
    pub enabled: bool,
    /// Próximo disparo por horário: (regra, "hoje às 19:00:00 (em 2 h 05 min)").
    pub next: Option<(String, String)>,
    /// Próximo disparo de cada regra por horário: (id da regra, quando).
    pub next_by_rule: Vec<(u32, String)>,
    /// Regras rodando agora (com esperas pendentes).
    pub running: usize,
    /// Mais recentes primeiro.
    pub log: Vec<AutomationLogEntry>,
}

pub(super) struct AutomationState {
    last_check: DateTime<Utc>,
    last_poll: Instant,
    streaming: Option<bool>,
    recording: Option<bool>,
    ended: HashMap<InputId, bool>,
    log: VecDeque<AutomationLogEntry>,
    running: usize,
}

/// Gravações sendo finalizadas (cada parada é um lote: a gravação, ou todos os
/// arquivos do MultiCorder) e as que já ficaram prontas no disco.
#[derive(Default)]
pub(super) struct FinishedRecordings {
    next: u64,
    /// Lote → (origem, arquivos ainda fechando, arquivos prontos).
    pending: HashMap<u64, (RecordingOrigin, usize, Vec<PathBuf>)>,
    /// Lotes prontos que a vigia ainda não viu.
    ready: Vec<(RecordingOrigin, Vec<PathBuf>)>,
    /// O último lote pronto ("Testar agora" usa estes arquivos).
    last: Vec<PathBuf>,
}

impl FinishedRecordings {
    /// Começa um lote de `outputs` saídas; devolve o número dele.
    pub(super) fn begin(&mut self, origin: RecordingOrigin, outputs: usize) -> u64 {
        let batch = self.next;
        self.next += 1;
        self.pending.insert(batch, (origin, outputs, Vec::new()));
        batch
    }

    /// Uma saída do lote terminou de fechar os arquivos dela.
    pub(super) fn file_done(&mut self, batch: u64, files: Vec<PathBuf>) {
        let Some((_, remaining, done)) = self.pending.get_mut(&batch) else {
            return;
        };
        done.extend(files);
        *remaining = remaining.saturating_sub(1);
        if *remaining == 0
            && let Some((origin, _, files)) = self.pending.remove(&batch)
            && !files.is_empty()
        {
            self.ready.push((origin, files));
        }
    }

    /// Lotes prontos desde a última vez (e guarda o último).
    fn take_ready(&mut self) -> Vec<(RecordingOrigin, Vec<PathBuf>)> {
        let ready = std::mem::take(&mut self.ready);
        if let Some((_, files)) = ready.last() {
            self.last.clone_from(files);
        }
        ready
    }
}

impl Default for AutomationState {
    fn default() -> Self {
        Self {
            last_check: Utc::now(),
            last_poll: Instant::now(),
            streaming: None,
            recording: None,
            ended: HashMap::new(),
            log: VecDeque::new(),
            running: 0,
        }
    }
}

impl Engine {
    /// Pede à Tela cheia para mostrar algo (ou fechar). Vale só o último
    /// pedido: sem interface (ex.: testes), nada se acumula.
    pub fn request_screen(&self, request: ScreenRequest) {
        *self.inner.screen_request.lock() = Some(request);
    }

    /// Pedido para a Tela cheia desde a última chamada (a interface chama a
    /// cada quadro). Chamada rápida.
    pub fn take_screen_request(&self) -> Option<ScreenRequest> {
        self.inner.screen_request.lock().take()
    }

    /// Cópia sem a thread de eventos, para as threads da automação.
    pub(super) fn from_inner(inner: Arc<Inner>) -> Engine {
        Engine {
            inner,
            event_thread: None,
        }
    }

    /// Regras e a chave geral.
    pub fn automation(&self) -> AutomationSettings {
        self.inner.settings.read().automation.clone()
    }

    /// Salva as regras (e a chave geral).
    pub fn set_automation(&self, automation: AutomationSettings) -> EngineResult<()> {
        self.update_settings(|s| s.automation = automation)
    }

    /// Liga/desliga a automação inteira.
    pub fn set_automation_enabled(&self, enabled: bool) -> EngineResult<()> {
        self.update_settings(|s| s.automation.enabled = enabled)
    }

    /// Próximos disparos, regras rodando e o registro.
    pub fn automation_status(&self) -> AutomationStatus {
        let settings = self.automation();
        let now = Utc::now();
        let mut next_by_rule = Vec::new();
        // Cada regra no fuso dela (o mesmo que o operador escolheu na regra).
        let mut first: Option<(DateTime<Utc>, String, String)> = None;
        for rule in settings.rules.iter().filter(|r| r.enabled) {
            if let Trigger::Horario(t) = &rule.trigger
                && let Some(at) = t.next_after(now)
            {
                next_by_rule.push((rule.id, describe_next_in(at, now, &t.timezone)));
                if first.as_ref().is_none_or(|(f, _, _)| at < *f) {
                    first = Some((at, rule.name.clone(), t.timezone.clone()));
                }
            }
        }
        let st = self.inner.automation.lock();
        AutomationStatus {
            enabled: settings.enabled,
            next: first
                .filter(|_| settings.enabled)
                .map(|(at, name, tz)| (name, describe_next_in(at, now, &tz))),
            next_by_rule,
            running: st.running,
            log: st.log.iter().cloned().collect(),
        }
    }

    /// "Testar agora": executa as ações da regra (mesmo com a automação desligada).
    pub fn run_rule_now(&self, id: u32) -> EngineResult<()> {
        let rule = self
            .automation()
            .rule(id)
            .cloned()
            .ok_or_else(|| EngineError::InvalidCapture("regra não encontrada".into()))?;
        let files = self.inner.finished.lock().last.clone();
        self.fire(rule, "teste", true, files);
        Ok(())
    }

    /// Arquivos da última gravação que terminou (MultiCorder: todos os dele).
    pub fn last_recording_files(&self) -> Vec<PathBuf> {
        self.inner.finished.lock().last.clone()
    }

    /// Liga a entrada na camada de overlay `channel` (0 a 3), se ainda não
    /// estiver. Recusa numa camada travada (é o caminho da API).
    pub fn overlay_in(&self, channel: usize, id: InputId) -> EngineResult<()> {
        if self.inner.layer_locked(channel) {
            return Err(EngineError::LayerLocked(channel + 1));
        }
        self.overlay_in_auto(channel, id);
        Ok(())
    }

    /// Automação: liga mesmo numa camada travada (ela é a única que pode).
    fn overlay_in_auto(&self, channel: usize, id: InputId) {
        let on = self
            .inner
            .mixer
            .overlays()
            .get(channel)
            .is_some_and(|o| o.input == Some(id) && !o.leaving);
        if !on {
            self.inner.mixer.overlay_in(channel, id);
        }
    }

    /// Entrada pelo nome (igual; senão, sem diferenciar maiúsculas e espaços).
    pub fn input_by_title(&self, title: &str) -> Option<InputId> {
        let inputs = self.inputs();
        let wanted = title.trim().to_lowercase();
        inputs
            .iter()
            .find(|i| i.title == title)
            .or_else(|| {
                inputs
                    .iter()
                    .find(|i| i.title.trim().to_lowercase() == wanted)
            })
            .map(|i| i.id)
    }

    /// Rotina da vigia (a cada volta da thread de automação).
    pub(super) fn automation_tick(&self) {
        let settings = {
            let s = self.inner.settings.read();
            if !s.automation.enabled {
                drop(s);
                // Desligada: só acompanha o relógio para não disparar o passado
                // quando ligar.
                let mut st = self.inner.automation.lock();
                st.last_check = Utc::now();
                st.streaming = None;
                st.recording = None;
                st.ended.clear();
                drop(st);
                self.inner.finished.lock().take_ready();
                return;
            }
            s.automation.clone()
        };

        // Horários.
        let now = Utc::now();
        let last = {
            let mut st = self.inner.automation.lock();
            std::mem::replace(&mut st.last_check, now)
        };
        let gap = (now - last).to_std().unwrap_or(Duration::MAX);
        if gap <= MAX_CLOCK_GAP {
            for rule in settings.rules.iter().filter(|r| r.enabled) {
                if let Trigger::Horario(t) = &rule.trigger
                    && t.fires_between(last, now)
                {
                    self.fire(rule.clone(), &t.describe(), false, Vec::new());
                }
            }
        } else if now > last {
            tracing::warn!(
                "automação: relógio pulou {} s; horários desse intervalo não disparam",
                gap.as_secs()
            );
        }

        // Gravações cujos arquivos ficaram prontos no disco.
        let ready = self.inner.finished.lock().take_ready();
        for (origem, files) in ready {
            let event = Trigger::GravacaoTerminou { origem };
            for rule in settings.rules.iter().filter(|r| r.enabled) {
                if triggers_match(&rule.trigger, &event) {
                    let cause = format!("{} ({})", origem_text(origem), arquivos(files.len()));
                    self.fire(rule.clone(), &cause, false, files.clone());
                }
            }
        }

        // Amostragem: transmissão, gravação e vídeos que terminaram.
        let poll = {
            let mut st = self.inner.automation.lock();
            let due = st.last_poll.elapsed() >= POLL_EVERY;
            if due {
                st.last_poll = Instant::now();
            }
            due
        };
        if !poll {
            return;
        }
        let streaming = self.is_streaming();
        let recording = self.is_recording();
        let inputs = self.inputs();
        let mut events: Vec<Trigger> = Vec::new();
        {
            let mut st = self.inner.automation.lock();
            match st.streaming.replace(streaming) {
                Some(false) if streaming => events.push(Trigger::TransmissaoComecou),
                Some(true) if !streaming => events.push(Trigger::TransmissaoParou),
                _ => {}
            }
            // "Gravação parou" dispara quando os arquivos ficam prontos (lote).
            if st.recording.replace(recording) == Some(false) && recording {
                events.push(Trigger::GravacaoComecou);
            }
            let mut seen = HashMap::with_capacity(inputs.len());
            for info in &inputs {
                let ended = info.state == PlaybackState::Ended;
                let before = st.ended.get(&info.id).copied();
                if before == Some(false) && ended {
                    events.push(Trigger::VideoTerminou {
                        input: info.title.clone(),
                    });
                }
                seen.insert(info.id, ended);
            }
            st.ended = seen;
        }
        for event in events {
            self.fire_matching(&settings, &event);
        }
    }

    /// Eventos do mixer: entrada entrou/saiu do Output.
    pub(super) fn automation_event(&self, event: &MixerEvent) {
        let MixerEvent::ProgramChanged { previous, current } = *event else {
            return;
        };
        if previous == current {
            return;
        }
        let settings = {
            let s = self.inner.settings.read();
            if !s.automation.enabled {
                return;
            }
            s.automation.clone()
        };
        let title = |id: Option<InputId>| {
            let id = id?;
            self.inputs()
                .into_iter()
                .find(|i| i.id == id)
                .map(|i| i.title)
        };
        if let Some(t) = title(previous) {
            self.fire_matching(&settings, &Trigger::SaiuDoAr { input: t });
        }
        if let Some(t) = title(current) {
            self.fire_matching(&settings, &Trigger::EntrouNoAr { input: t });
        }
    }

    /// Dispara as regras ligadas cujo gatilho é `event`.
    fn fire_matching(&self, settings: &AutomationSettings, event: &Trigger) {
        for rule in settings.rules.iter().filter(|r| r.enabled) {
            if triggers_match(&rule.trigger, event) {
                self.fire(rule.clone(), &event.describe(), false, Vec::new());
            }
        }
    }

    /// Executa os passos da regra numa thread própria (com as esperas).
    /// `files`: arquivos da gravação que terminou (para "Copiar os arquivos").
    fn fire(&self, rule: AutomationRule, cause: &str, test: bool, files: Vec<PathBuf>) {
        tracing::info!(regra = %rule.name, "automação: {cause}");
        self.log(&rule.name, format!("disparou: {cause}"), true);
        self.inner.automation.lock().running += 1;
        let weak: Weak<Inner> = Arc::downgrade(&self.inner);
        let spawned = thread::Builder::new()
            .name("sintonia-regra".into())
            .spawn(move || {
                run_steps(&weak, &rule, test, &files);
                if let Some(inner) = weak.upgrade() {
                    let mut st = inner.automation.lock();
                    st.running = st.running.saturating_sub(1);
                }
            });
        if let Err(e) = spawned {
            let mut st = self.inner.automation.lock();
            st.running = st.running.saturating_sub(1);
            drop(st);
            self.log(
                "automação",
                format!("não foi possível executar: {e}"),
                false,
            );
        }
    }

    fn log(&self, rule: &str, text: String, ok: bool) {
        if !ok {
            tracing::warn!(regra = %rule, "automação: {text}");
        }
        let mut st = self.inner.automation.lock();
        st.log.push_front(AutomationLogEntry {
            time: Local::now().format("%H:%M:%S").to_string(),
            rule: rule.to_owned(),
            text,
            ok,
        });
        st.log.truncate(LOG_MAX);
    }

    /// Leva a entrada ao Output do jeito escolhido.
    fn take(&self, id: InputId, mode: TakeMode) {
        match mode {
            TakeMode::Corte => self.cut_input(id),
            TakeMode::QuickPlay => self.quick_play_input(id),
            TakeMode::Botao(n) => {
                self.set_preview(Some(id));
                self.transition_slot(usize::from(n.clamp(1, 4)) - 1);
            }
        }
    }

    /// Faz uma ação. `Ok` traz o que aconteceu, para o registro.
    fn run_action(&self, action: &Action, files: &[PathBuf]) -> Result<String, String> {
        let input = |name: &str| {
            self.input_by_title(name)
                .ok_or_else(|| format!("entrada \"{name}\" não existe"))
        };
        let layer = |channel: u8| {
            let ch = usize::from(channel.clamp(1, 4)) - 1;
            (ch, ch + 1)
        };
        match action {
            Action::IniciarTransmissao { destination } if !destination.trim().is_empty() => {
                let i = self
                    .stream_destination_by_name(destination)
                    .ok_or_else(|| format!("destino \"{destination}\" não existe"))?;
                let busy = self
                    .stream_infos()
                    .get(i)
                    .is_some_and(|s| s.state.is_active());
                if busy {
                    return Ok(format!("{destination} já estava no ar"));
                }
                self.start_stream_destination(i)
                    .map_err(|e| e.to_string())?;
                Ok(format!("transmissão iniciada em {destination}"))
            }
            Action::IniciarTransmissao { .. } => {
                if self.is_streaming() {
                    return Ok("a transmissão já estava no ar".into());
                }
                self.start_streaming().map_err(|e| e.to_string())?;
                Ok("transmissão iniciada".into())
            }
            Action::PararTransmissao { destination } if !destination.trim().is_empty() => {
                let i = self
                    .stream_destination_by_name(destination)
                    .ok_or_else(|| format!("destino \"{destination}\" não existe"))?;
                self.stop_stream_destination(i);
                Ok(format!("transmissão parada em {destination}"))
            }
            Action::PararTransmissao { .. } => {
                self.stop_streaming();
                Ok("transmissão parada".into())
            }
            Action::IniciarGravacao => {
                if self.is_recording() {
                    return Ok("já estava gravando".into());
                }
                let path = self.start_recording().map_err(|e| e.to_string())?;
                Ok(format!(
                    "gravando em {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ))
            }
            Action::PararGravacao => {
                self.stop_recording();
                Ok("gravação parada".into())
            }
            Action::IniciarMultiCorder => {
                if self.is_multicorder() {
                    return Ok("o MultiCorder já estava gravando".into());
                }
                let n = self.start_multicorder().map_err(|e| e.to_string())?;
                Ok(format!("MultiCorder gravando {}", arquivos(n)))
            }
            Action::PararMultiCorder => {
                self.stop_multicorder();
                Ok("MultiCorder parado".into())
            }
            Action::IniciarExterna { saida } if !saida.trim().is_empty() => {
                let label = self
                    .start_external_output(saida)
                    .map_err(|e| e.to_string())?;
                Ok(format!("saída externa no ar: {label}"))
            }
            Action::IniciarExterna { .. } => {
                if self.is_external() {
                    return Ok("a Externa já estava ligada".into());
                }
                let n = self.start_external().map_err(|e| e.to_string())?;
                Ok(format!("Externa ligada ({n} saída(s))"))
            }
            Action::PararExterna { saida } if !saida.trim().is_empty() => {
                let was = self
                    .stop_external_output(saida)
                    .map_err(|e| e.to_string())?;
                Ok(if was {
                    format!("saída externa {} desligada", saida.trim())
                } else {
                    format!("a saída externa {} já estava desligada", saida.trim())
                })
            }
            Action::PararExterna { .. } => {
                self.stop_external();
                Ok("Externa desligada".into())
            }
            Action::Output { input: name, mode } => {
                let id = input(name)?;
                self.take(id, *mode);
                Ok(format!("{name} no Output"))
            }
            Action::TocarNoOutput { input: name, mode } => {
                let id = input(name)?;
                // Câmeras e imagens não voltam ao início: só entram no ar.
                let _ = self.restart(id);
                let _ = self.play(id);
                self.take(id, *mode);
                Ok(format!("{name} tocando do início no Output"))
            }
            Action::Preview { input: name } => {
                self.set_preview(Some(input(name)?));
                Ok(format!("{name} no Preview"))
            }
            Action::OverlayLigar {
                channel,
                input: name,
            } => {
                let id = input(name)?;
                let (ch, n) = layer(*channel);
                self.overlay_in_auto(ch, id);
                Ok(format!("{name} na camada {n}"))
            }
            Action::OverlayDesligar { channel } => {
                let (ch, n) = layer(*channel);
                // A automação tira mesmo de uma camada travada.
                self.inner.overlay_out(ch);
                Ok(format!("camada {n} tirada"))
            }
            Action::OverlayDesligarTodas => {
                // A automação tira também as camadas travadas.
                self.inner.overlay_out_everything();
                Ok("todas as camadas tiradas".into())
            }
            Action::Play { input: name } => {
                self.play(input(name)?).map_err(|e| e.to_string())?;
                Ok(format!("play em {name}"))
            }
            Action::Pausar { input: name } => {
                self.pause(input(name)?).map_err(|e| e.to_string())?;
                Ok(format!("{name} pausada"))
            }
            Action::VoltarAoInicio { input: name } => {
                self.restart(input(name)?).map_err(|e| e.to_string())?;
                Ok(format!("{name} no início"))
            }
            Action::PlayListIniciar { name } if !name.trim().is_empty() => {
                self.playlist_start_named(name).map_err(|e| e.to_string())?;
                Ok(format!("PlayList {name} iniciada"))
            }
            Action::PlayListIniciar { .. } => {
                if self.playlist().items.is_empty() {
                    return Err("a PlayList escolhida está vazia".into());
                }
                self.playlist_start(0);
                Ok("PlayList iniciada".into())
            }
            Action::PlayListEscolher { name } => {
                self.playlist_select_named(name)
                    .map_err(|e| e.to_string())?;
                Ok(format!("PlayList {name} pronta (botão PlayList toca)"))
            }
            Action::PlayListParar => {
                self.playlist_stop();
                Ok("PlayList parada".into())
            }
            Action::PlayListProximo => {
                self.playlist_next();
                Ok("próximo item da PlayList".into())
            }
            Action::FadeToBlack => {
                self.toggle_fade_to_black();
                Ok("Fade To Black".into())
            }
            Action::CopiarArquivos { pasta } => copy_files(files, pasta),
            Action::VerticalLigar => {
                if self.is_vertical_on() {
                    return Ok("a saída vertical já estava ligada".into());
                }
                self.set_vertical_enabled(true).map_err(|e| e.to_string())?;
                Ok("saída vertical ligada".into())
            }
            Action::VerticalDesligar => {
                let busy = self.is_vertical_busy();
                self.set_vertical_enabled(false)
                    .map_err(|e| e.to_string())?;
                Ok(if busy {
                    "saída vertical desligada (destinos 9:16 e gravação vertical parados)".into()
                } else {
                    "saída vertical desligada".into()
                })
            }
            Action::VerticalModelo { modelo } => {
                self.set_vertical_model(*modelo)
                    .map_err(|e| e.to_string())?;
                Ok(format!("vertical no modelo {}", modelo.label()))
            }
            Action::TelaCheia {
                mostrar,
                input: name,
            } => {
                let request = match mostrar {
                    TelaCheiaMostra::Output => ScreenRequest::Output,
                    TelaCheiaMostra::Preview => ScreenRequest::Preview,
                    TelaCheiaMostra::MultiView => ScreenRequest::MultiView,
                    TelaCheiaMostra::Vertical => ScreenRequest::Vertical,
                    TelaCheiaMostra::Entrada => ScreenRequest::Input(input(name)?),
                    TelaCheiaMostra::Fechar => ScreenRequest::Close,
                };
                self.request_screen(request);
                Ok(match mostrar {
                    TelaCheiaMostra::Fechar => "tela cheia fechada".into(),
                    TelaCheiaMostra::Entrada => format!("tela cheia mostrando {name}"),
                    other => format!("tela cheia mostrando {}", other.label()),
                })
            }
            Action::ChamarApi {
                metodo,
                url,
                cabecalho,
                valor,
                corpo,
            } => call_api(*metodo, url, cabecalho, valor, corpo),
            Action::OuvirLigar => {
                if self.monitor_info().enabled {
                    return Ok("Ouvir no computador já estava ligado".into());
                }
                self.set_monitor_enabled(true).map_err(|e| e.to_string())?;
                let m = self.monitor_info();
                match m.error {
                    Some(e) => Err(format!("Ouvir no computador ({}): {e}", m.device)),
                    None => Ok(format!("Ouvir no computador ligado ({})", m.device)),
                }
            }
            Action::OuvirDesligar => {
                if !self.monitor_info().enabled {
                    return Ok("Ouvir no computador já estava desligado".into());
                }
                self.set_monitor_enabled(false).map_err(|e| e.to_string())?;
                Ok("Ouvir no computador desligado".into())
            }
        }
    }
}

/// Tempo máximo de uma chamada da ação "Chamar API".
const API_TIMEOUT: Duration = Duration::from_secs(10);

/// Chama a API de outro programa (encoder, playout, Companion…). Bloqueia até
/// `API_TIMEOUT`: roda na thread da regra, nunca na da interface. O texto de
/// volta (registro) não leva o `?…` do endereço nem o valor do cabeçalho.
fn call_api(
    method: HttpMethod,
    url: &str,
    header: &str,
    value: &str,
    body: &str,
) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("informe o endereço".into());
    }
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("o endereço precisa começar com http:// ou https://".into());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(API_TIMEOUT))
        .http_status_as_error(false)
        .user_agent("SintoniaStream")
        .build()
        .into();
    let (header, value, body) = (header.trim(), value.trim(), body.trim());
    let response = match method {
        HttpMethod::Get | HttpMethod::Delete => {
            let mut request = if method == HttpMethod::Get {
                agent.get(url)
            } else {
                agent.delete(url)
            };
            if !header.is_empty() {
                request = request.header(header, value);
            }
            request.call()
        }
        HttpMethod::Post | HttpMethod::Put => {
            let mut request = if method == HttpMethod::Post {
                agent.post(url)
            } else {
                agent.put(url)
            };
            if !header.is_empty() {
                request = request.header(header, value);
            }
            if body.is_empty() {
                request.send_empty()
            } else {
                let json = body.starts_with('{') || body.starts_with('[');
                request
                    .content_type(if json {
                        "application/json"
                    } else {
                        "text/plain; charset=utf-8"
                    })
                    .send(body)
            }
        }
    }
    .map_err(|e| api_error(&e))?;
    let status = response.status();
    let code = status.as_u16();
    let answer = match status.canonical_reason() {
        Some(reason) => format!("respondeu {code} {reason}"),
        None => format!("respondeu {code}"),
    };
    if status.is_success() {
        return Ok(format!("{} {} {answer}", method.label(), safe_url(url)));
    }
    let hint = match code {
        401 | 403 => " (acesso negado: confira a chave)",
        404 => " (endereço não encontrado)",
        405 => " (o outro programa não aceita esse método)",
        _ => "",
    };
    Err(format!("{answer}{hint}"))
}

/// Erro da chamada em português, sem o endereço (pode ter a chave).
fn api_error(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => format!("não respondeu em {} s", API_TIMEOUT.as_secs()),
        ureq::Error::HostNotFound => "servidor não encontrado (confira o endereço)".into(),
        ureq::Error::ConnectionFailed | ureq::Error::Io(_) => {
            "sem conexão (o outro programa está aberto? confira o IP e a porta)".into()
        }
        ureq::Error::BadUri(_) => "endereço inválido".into(),
        ureq::Error::Http(_) => "cabeçalho inválido (confira o nome e o valor)".into(),
        _ => "a chamada falhou".into(),
    }
}

/// Os passos de uma regra, em ordem, com as esperas. Para se o programa
/// fechar, a regra for apagada/desligada ou a automação for desligada (um teste
/// manual só para se o programa fechar).
fn run_steps(weak: &Weak<Inner>, rule: &AutomationRule, test: bool, files: &[PathBuf]) {
    for step in &rule.steps {
        let wait = Duration::from_secs_f32(step.delay_secs.clamp(0.0, 24.0 * 3600.0));
        let until = Instant::now() + wait;
        while Instant::now() < until {
            thread::sleep((until - Instant::now()).min(Duration::from_millis(100)));
            if !still_wanted(weak, rule.id, test) {
                return;
            }
        }
        let Some(inner) = weak.upgrade() else { return };
        if !still_wanted(weak, rule.id, test) {
            return;
        }
        let engine = Engine::from_inner(inner);
        if let Action::CopiarArquivos { pasta } = &step.action
            && !files.is_empty()
            && !pasta.trim().is_empty()
        {
            engine.log(
                &rule.name,
                format!(
                    "copiando {} ({}) para {}…",
                    arquivos(files.len()),
                    size_text(files.iter().map(|f| file_len(f)).sum()),
                    pasta.trim()
                ),
                true,
            );
        }
        match engine.run_action(&step.action, files) {
            Ok(text) => engine.log(&rule.name, text, true),
            Err(e) => engine.log(
                &rule.name,
                format!("{}: {e}", step.action.describe()),
                false,
            ),
        }
    }
}

fn still_wanted(weak: &Weak<Inner>, rule: u32, test: bool) -> bool {
    let Some(inner) = weak.upgrade() else {
        return false;
    };
    if inner.stop.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    if test {
        return true;
    }
    let s = inner.settings.read();
    s.automation.enabled && s.automation.rule(rule).is_some_and(|r| r.enabled)
}

fn origem_text(origem: RecordingOrigin) -> &'static str {
    match origem {
        RecordingOrigin::MultiCorder => "arquivos do MultiCorder prontos",
        _ => "arquivo da gravação pronto",
    }
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// "820 MB", "1,4 GB".
fn size_text(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let mb = bytes as f64 / MB;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0).replace('.', ",")
    } else if mb >= 1.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{} KB", (bytes / 1024).max(1))
    }
}

/// Copia os arquivos para a pasta (local ou de rede). Cada um é copiado com a
/// extensão `.copiando` e renomeado no fim, para quem vigia a pasta (edição,
/// NAS) nunca pegar um arquivo pela metade. Não sobrescreve: "nome (2).mp4".
fn copy_files(files: &[PathBuf], pasta: &str) -> Result<String, String> {
    let pasta = pasta.trim();
    if pasta.is_empty() {
        return Err("escolha a pasta de destino".into());
    }
    if files.is_empty() {
        return Err(
            "nenhuma gravação terminou ainda (use com o gatilho \"Gravação parou\")".into(),
        );
    }
    let dir = Path::new(pasta);
    std::fs::create_dir_all(dir).map_err(|e| format!("a pasta {pasta} não abriu: {e}"))?;
    let mut total = 0u64;
    for file in files {
        let name = file
            .file_name()
            .ok_or_else(|| format!("{} não é um arquivo", file.display()))?;
        let target = free_name(dir, Path::new(name));
        let mut partial = target.clone().into_os_string();
        partial.push(".copiando");
        let partial = PathBuf::from(partial);
        let copied = std::fs::copy(file, &partial)
            .and_then(|n| std::fs::rename(&partial, &target).map(|()| n));
        match copied {
            Ok(n) => total += n,
            Err(e) => {
                let _ = std::fs::remove_file(&partial);
                return Err(format!(
                    "{} não foi copiado para {pasta}: {e}",
                    name.to_string_lossy()
                ));
            }
        }
    }
    let copiados = if files.len() == 1 {
        "1 arquivo copiado".to_owned()
    } else {
        format!("{} arquivos copiados", files.len())
    };
    Ok(format!("{copiados} para {pasta} ({})", size_text(total)))
}

/// "1 arquivo", "3 arquivos" (registro da automação, que o operador lê).
fn arquivos(n: usize) -> String {
    if n == 1 {
        "1 arquivo".to_owned()
    } else {
        format!("{n} arquivos")
    }
}

/// `dir/nome.ext`, ou `dir/nome (2).ext`… se já existir.
fn free_name(dir: &Path, name: &Path) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let ext = name
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// O gatilho da regra corresponde ao acontecimento? (entradas pelo nome, sem
/// diferenciar maiúsculas e espaços nas pontas.)
fn triggers_match(rule: &Trigger, event: &Trigger) -> bool {
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    match (rule, event) {
        (Trigger::EntrouNoAr { input: a }, Trigger::EntrouNoAr { input: b })
        | (Trigger::SaiuDoAr { input: a }, Trigger::SaiuDoAr { input: b })
        | (Trigger::VideoTerminou { input: a }, Trigger::VideoTerminou { input: b }) => same(a, b),
        (Trigger::GravacaoTerminou { origem: a }, Trigger::GravacaoTerminou { origem: b }) => {
            a.accepts(*b)
        }
        (Trigger::Horario(_), _) => false,
        (a, b) => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers_match_by_input_name() {
        let rule = Trigger::EntrouNoAr {
            input: "Câmera 2".into(),
        };
        assert!(triggers_match(
            &rule,
            &Trigger::EntrouNoAr {
                input: " CÂMERA 2 ".into()
            }
        ));
        assert!(!triggers_match(
            &rule,
            &Trigger::SaiuDoAr {
                input: "Câmera 2".into()
            }
        ));
        assert!(triggers_match(
            &Trigger::TransmissaoComecou,
            &Trigger::TransmissaoComecou
        ));
        assert!(!triggers_match(
            &Trigger::GravacaoComecou,
            &Trigger::GravacaoTerminou {
                origem: RecordingOrigin::Qualquer
            }
        ));
        let done = |origem| Trigger::GravacaoTerminou { origem };
        assert!(triggers_match(
            &done(RecordingOrigin::Qualquer),
            &done(RecordingOrigin::MultiCorder)
        ));
        assert!(!triggers_match(
            &done(RecordingOrigin::Gravacao),
            &done(RecordingOrigin::MultiCorder)
        ));
    }

    #[test]
    fn a_batch_is_ready_only_when_every_file_closed() {
        let mut f = FinishedRecordings::default();
        let b = f.begin(RecordingOrigin::MultiCorder, 2);
        f.file_done(b, vec![PathBuf::from("a.mkv")]);
        assert!(f.take_ready().is_empty());
        f.file_done(b, vec![PathBuf::from("b.mkv")]);
        let ready = f.take_ready();
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].1.len(), 2);
        assert_eq!(f.last.len(), 2);
        // Gravação que não gerou arquivo (falhou ao abrir): nada a avisar.
        let b = f.begin(RecordingOrigin::Gravacao, 1);
        f.file_done(b, Vec::new());
        assert!(f.take_ready().is_empty());
    }

    #[test]
    fn copies_never_overwrite() {
        let dir = std::env::temp_dir().join(format!("sintonia-nome-livre-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("pasta");
        let name = Path::new("Sintonia 2026-12-02 19-00-00.mp4");
        assert_eq!(free_name(&dir, name), dir.join(name));
        std::fs::write(dir.join(name), b"x").expect("arquivo");
        assert_eq!(
            free_name(&dir, name),
            dir.join("Sintonia 2026-12-02 19-00-00 (2).mp4")
        );
        assert_eq!(size_text(3 * 1024 * 1024 * 1024 / 2), "1,5 GB");
        assert_eq!(size_text(820 * 1024 * 1024), "820 MB");
        assert!(copy_files(&[], "D:/x").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
