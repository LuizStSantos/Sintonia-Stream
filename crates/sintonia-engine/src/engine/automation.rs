//! Automação: vigia horários e acontecimentos (entrada no Output, vídeo que
//! terminou, transmissão/gravação começou ou parou) e executa as ações das
//! regras "quando X, faça Y".
//!
//! A vigia roda na thread `sintonia-automation` (a mesma dos eventos do
//! mixer). Cada disparo executa os passos da regra numa thread própria, com as
//! esperas entre eles, para nunca atrasar a vigia nem a interface.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, Utc};
use sintonia_core::InputId;
use sintonia_core::automation::{
    Action, AutomationRule, AutomationSettings, TakeMode, Trigger, describe_next,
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
        let mut first: Option<(DateTime<Utc>, String)> = None;
        for rule in settings.rules.iter().filter(|r| r.enabled) {
            if let Trigger::Horario(t) = &rule.trigger
                && let Some(at) = t.next_after(now)
            {
                next_by_rule.push((rule.id, describe_next(at, now)));
                if first.as_ref().is_none_or(|(f, _)| at < *f) {
                    first = Some((at, rule.name.clone()));
                }
            }
        }
        let st = self.inner.automation.lock();
        AutomationStatus {
            enabled: settings.enabled,
            next: first
                .filter(|_| settings.enabled)
                .map(|(at, name)| (name, describe_next(at, now))),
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
        self.fire(rule, "teste", true);
        Ok(())
    }

    /// Liga a entrada na camada de overlay `channel` (0 a 3), se ainda não estiver.
    pub fn overlay_in(&self, channel: usize, id: InputId) {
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
                    self.fire(rule.clone(), &t.describe(), false);
                }
            }
        } else if now > last {
            tracing::warn!(
                "automação: relógio pulou {} s; horários desse intervalo não disparam",
                gap.as_secs()
            );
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
            match st.recording.replace(recording) {
                Some(false) if recording => events.push(Trigger::GravacaoComecou),
                Some(true) if !recording => events.push(Trigger::GravacaoParou),
                _ => {}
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
                self.fire(rule.clone(), &event.describe(), false);
            }
        }
    }

    /// Executa os passos da regra numa thread própria (com as esperas).
    fn fire(&self, rule: AutomationRule, cause: &str, test: bool) {
        tracing::info!(regra = %rule.name, "automação: {cause}");
        self.log(&rule.name, format!("disparou: {cause}"), true);
        self.inner.automation.lock().running += 1;
        let weak: Weak<Inner> = Arc::downgrade(&self.inner);
        let spawned = thread::Builder::new()
            .name("sintonia-regra".into())
            .spawn(move || {
                run_steps(&weak, &rule, test);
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

    /// Faz uma ação. `Ok` traz o que aconteceu, para o registro.
    fn run_action(&self, action: &Action) -> Result<String, String> {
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
                Ok(format!("MultiCorder gravando {n} arquivo(s)"))
            }
            Action::PararMultiCorder => {
                self.stop_multicorder();
                Ok("MultiCorder parado".into())
            }
            Action::IniciarExterna => {
                if self.is_external() {
                    return Ok("a Externa já estava ligada".into());
                }
                let n = self.start_external().map_err(|e| e.to_string())?;
                Ok(format!("Externa ligada ({n} saída(s))"))
            }
            Action::PararExterna => {
                self.stop_external();
                Ok("Externa desligada".into())
            }
            Action::Output { input: name, mode } => {
                let id = input(name)?;
                match mode {
                    TakeMode::Corte => self.cut_input(id),
                    TakeMode::QuickPlay => self.quick_play_input(id),
                    TakeMode::Botao(n) => {
                        self.set_preview(Some(id));
                        self.transition_slot(usize::from((*n).clamp(1, 4)) - 1);
                    }
                }
                Ok(format!("{name} no Output"))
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
                self.overlay_in(ch, id);
                Ok(format!("{name} na camada {n}"))
            }
            Action::OverlayDesligar { channel } => {
                let (ch, n) = layer(*channel);
                self.overlay_out(ch);
                Ok(format!("camada {n} tirada"))
            }
            Action::OverlayDesligarTodas => {
                self.overlay_out_all();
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
        }
    }
}

/// Os passos de uma regra, em ordem, com as esperas. Para se o programa
/// fechar, a regra for apagada/desligada ou a automação for desligada (um teste
/// manual só para se o programa fechar).
fn run_steps(weak: &Weak<Inner>, rule: &AutomationRule, test: bool) {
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
        match engine.run_action(&step.action) {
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

/// O gatilho da regra corresponde ao acontecimento? (entradas pelo nome, sem
/// diferenciar maiúsculas e espaços nas pontas.)
fn triggers_match(rule: &Trigger, event: &Trigger) -> bool {
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    match (rule, event) {
        (Trigger::EntrouNoAr { input: a }, Trigger::EntrouNoAr { input: b })
        | (Trigger::SaiuDoAr { input: a }, Trigger::SaiuDoAr { input: b })
        | (Trigger::VideoTerminou { input: a }, Trigger::VideoTerminou { input: b }) => same(a, b),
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
            &Trigger::GravacaoParou
        ));
    }
}
