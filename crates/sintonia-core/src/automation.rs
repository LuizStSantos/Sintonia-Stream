//! Automação: regras "quando X, faça Y".
//!
//! Exemplos: "todo domingo às 18:55 (Brasília), iniciar a transmissão e a
//! gravação"; "quando a Câmera 2 entrar no Output, ligar o título na camada 1 e
//! tirar depois de 8 s"; "quando o VT de abertura terminar, cortar para a
//! Câmera 1". Aqui ficam só os tipos e as contas de horário (com fuso e horário
//! de verão, pela base IANA); quem vigia e executa é a engine.
//!
//! Entradas são citadas pelo **nome** (sobrevive a presets e a reiniciar o
//! programa; ids mudam a cada abertura).

use std::str::FromStr;

use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, Local, LocalResult, NaiveDate, NaiveDateTime,
    NaiveTime, Offset, TimeZone, Utc, Weekday,
};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

/// Fusos mais usados (IANA, rótulo). `""` = o relógio do computador.
pub const TIMEZONES: &[(&str, &str)] = &[
    ("", "Horário do computador"),
    ("America/Sao_Paulo", "Brasília (São Paulo, Rio, BH, Sul)"),
    ("America/Bahia", "Salvador"),
    ("America/Fortaleza", "Fortaleza, Recife, Natal"),
    ("America/Belem", "Belém"),
    ("America/Manaus", "Manaus"),
    ("America/Cuiaba", "Cuiabá"),
    ("America/Campo_Grande", "Campo Grande"),
    ("America/Porto_Velho", "Porto Velho"),
    ("America/Rio_Branco", "Rio Branco (Acre)"),
    ("America/Noronha", "Fernando de Noronha"),
    ("America/Argentina/Buenos_Aires", "Buenos Aires"),
    ("America/Santiago", "Santiago"),
    ("America/Montevideo", "Montevidéu"),
    ("America/Asuncion", "Assunção"),
    ("America/Bogota", "Bogotá"),
    ("America/Lima", "Lima"),
    ("America/Mexico_City", "Cidade do México"),
    ("America/New_York", "Nova York, Miami"),
    ("America/Chicago", "Chicago"),
    ("America/Denver", "Denver"),
    ("America/Los_Angeles", "Los Angeles"),
    ("Europe/Lisbon", "Lisboa"),
    ("Europe/London", "Londres"),
    ("Europe/Madrid", "Madri"),
    ("Europe/Paris", "Paris"),
    ("Europe/Berlin", "Berlim"),
    ("Europe/Rome", "Roma"),
    ("Africa/Luanda", "Luanda"),
    ("Africa/Maputo", "Maputo"),
    ("Asia/Tokyo", "Tóquio"),
    ("Australia/Sydney", "Sydney"),
    ("UTC", "UTC"),
];

/// Rótulo curto de um fuso (o nome da lista ou o próprio IANA).
pub fn timezone_label(tz: &str) -> String {
    TIMEZONES
        .iter()
        .find(|(id, _)| *id == tz)
        .map_or_else(|| tz.to_owned(), |(_, l)| (*l).to_owned())
}

/// O fuso existe na base IANA (ou é o do computador).
pub fn timezone_is_valid(tz: &str) -> bool {
    tz.trim().is_empty() || Tz::from_str(tz.trim()).is_ok()
}

/// Liga/desliga a automação e as regras.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationSettings {
    /// Chave geral: desligada, nenhuma regra dispara.
    pub enabled: bool,
    pub rules: Vec<AutomationRule>,
}

impl AutomationSettings {
    pub fn next_rule_id(&self) -> u32 {
        self.rules.iter().map(|r| r.id).max().unwrap_or(0) + 1
    }

    pub fn rule(&self, id: u32) -> Option<&AutomationRule> {
        self.rules.iter().find(|r| r.id == id)
    }

    /// Mantém as ações de transmissão apontando para os destinos pelo nome
    /// atual. `before`/`after` são os nomes de cada destino (na ordem) antes e
    /// depois de mudar as configurações; "Destino N" também vale para o N-ésimo.
    /// Devolve se alguma regra mudou.
    pub fn sync_destination_names(&mut self, before: &[String], after: &[String]) -> bool {
        let mut changed = false;
        for step in self.rules.iter_mut().flat_map(|r| r.steps.iter_mut()) {
            let (Action::IniciarTransmissao { destination }
            | Action::PararTransmissao { destination }) = &mut step.action
            else {
                continue;
            };
            let wanted = destination.trim().to_lowercase();
            if wanted.is_empty() {
                continue;
            }
            let index = before
                .iter()
                .position(|b| b.trim().to_lowercase() == wanted)
                .or_else(|| destination_number(&wanted));
            if let Some(name) = index.and_then(|i| after.get(i))
                && name != destination
            {
                destination.clone_from(name);
                changed = true;
            }
        }
        changed
    }
}

/// "destino 3" → 2 (posição na lista).
pub fn destination_number(text: &str) -> Option<usize> {
    let n: usize = text
        .trim()
        .to_lowercase()
        .strip_prefix("destino")?
        .trim()
        .parse()
        .ok()?;
    n.checked_sub(1)
}

/// Uma regra: quando `trigger`, faça `steps` (em ordem, com esperas).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationRule {
    pub id: u32,
    pub name: String,
    pub enabled: bool,
    pub trigger: Trigger,
    pub steps: Vec<Step>,
}

impl Default for AutomationRule {
    fn default() -> Self {
        Self {
            id: 0,
            name: "Nova regra".into(),
            enabled: true,
            trigger: Trigger::default(),
            steps: vec![Step::default()],
        }
    }
}

/// Quando a regra dispara.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Trigger {
    /// Num horário, num fuso, em certos dias da semana (ou numa data só).
    Horario(TimeTrigger),
    /// A entrada foi para o Output.
    EntrouNoAr {
        input: String,
    },
    /// A entrada saiu do Output.
    SaiuDoAr {
        input: String,
    },
    /// O vídeo/áudio da entrada chegou ao fim (sem loop).
    VideoTerminou {
        input: String,
    },
    TransmissaoComecou,
    TransmissaoParou,
    GravacaoComecou,
    /// A gravação parou e os arquivos ficaram prontos (fechados no disco). O
    /// antigo "gravacao_parou" (sem origem) abre como este, para qualquer gravação.
    #[serde(alias = "gravacao_parou")]
    GravacaoTerminou {
        #[serde(default)]
        origem: RecordingOrigin,
    },
}

/// Qual gravação: a normal, a do MultiCorder ou qualquer uma.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingOrigin {
    #[default]
    Qualquer,
    Gravacao,
    MultiCorder,
}

impl RecordingOrigin {
    pub const ALL: [Self; 3] = [Self::Qualquer, Self::Gravacao, Self::MultiCorder];

    /// Para a lista: "Qualquer gravação", "Gravação (botão Gravar)", "MultiCorder".
    pub const fn label(self) -> &'static str {
        match self {
            Self::Qualquer => "Qualquer gravação",
            Self::Gravacao => "Gravação (botão Gravar)",
            Self::MultiCorder => "MultiCorder",
        }
    }

    /// "o MultiCorder parou (arquivos prontos)".
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Qualquer => "uma gravação parou (arquivos prontos)",
            Self::Gravacao => "a gravação parou (arquivos prontos)",
            Self::MultiCorder => "o MultiCorder parou (arquivos prontos)",
        }
    }

    /// `self` (da regra) aceita o que aconteceu (`event`)?
    pub fn accepts(self, event: Self) -> bool {
        self == Self::Qualquer || self == event
    }
}

impl Default for Trigger {
    fn default() -> Self {
        Self::Horario(TimeTrigger::default())
    }
}

impl Trigger {
    /// Todos os tipos, para a lista da interface (com o rótulo).
    pub const KINDS: &'static [&'static str] = &[
        "Horário",
        "Entrada entrou no Output",
        "Entrada saiu do Output",
        "Vídeo terminou",
        "Transmissão começou",
        "Transmissão parou",
        "Gravação começou",
        "Gravação parou",
    ];

    /// Índice em [`Trigger::KINDS`].
    pub fn kind_index(&self) -> usize {
        match self {
            Self::Horario(_) => 0,
            Self::EntrouNoAr { .. } => 1,
            Self::SaiuDoAr { .. } => 2,
            Self::VideoTerminou { .. } => 3,
            Self::TransmissaoComecou => 4,
            Self::TransmissaoParou => 5,
            Self::GravacaoComecou => 6,
            Self::GravacaoTerminou { .. } => 7,
        }
    }

    /// Gatilho do tipo `index`, mantendo a entrada citada quando dá.
    pub fn with_kind(&self, index: usize) -> Self {
        let input = self.input().unwrap_or_default().to_owned();
        match index {
            1 => Self::EntrouNoAr { input },
            2 => Self::SaiuDoAr { input },
            3 => Self::VideoTerminou { input },
            4 => Self::TransmissaoComecou,
            5 => Self::TransmissaoParou,
            6 => Self::GravacaoComecou,
            7 => Self::GravacaoTerminou {
                origem: RecordingOrigin::default(),
            },
            _ => match self {
                Self::Horario(t) => Self::Horario(t.clone()),
                _ => Self::Horario(TimeTrigger::default()),
            },
        }
    }

    /// Entrada citada pelo gatilho.
    pub fn input(&self) -> Option<&str> {
        match self {
            Self::EntrouNoAr { input }
            | Self::SaiuDoAr { input }
            | Self::VideoTerminou { input } => Some(input),
            _ => None,
        }
    }

    /// Frase curta: "Domingo às 18:55 (Brasília)", "Câmera 2 entrou no Output".
    pub fn describe(&self) -> String {
        match self {
            Self::Horario(t) => t.describe(),
            Self::EntrouNoAr { input } => format!("{} entrou no Output", or_any(input)),
            Self::SaiuDoAr { input } => format!("{} saiu do Output", or_any(input)),
            Self::VideoTerminou { input } => format!("{} terminou", or_any(input)),
            Self::TransmissaoComecou => "a transmissão começou".into(),
            Self::TransmissaoParou => "a transmissão parou".into(),
            Self::GravacaoComecou => "a gravação começou".into(),
            Self::GravacaoTerminou { origem } => origem.describe().into(),
        }
    }
}

fn or_any(input: &str) -> &str {
    if input.trim().is_empty() {
        "(escolha a entrada)"
    } else {
        input
    }
}

/// Disparo por horário.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimeTrigger {
    /// "HH:MM" ou "HH:MM:SS".
    pub time: String,
    /// IANA ("America/Sao_Paulo"); vazio = relógio do computador.
    pub timezone: String,
    /// Dias da semana, de segunda (0) a domingo (6).
    pub days: [bool; 7],
    /// "AAAA-MM-DD": só nesse dia (os dias da semana são ignorados).
    pub date: Option<String>,
}

impl Default for TimeTrigger {
    fn default() -> Self {
        Self {
            time: "19:00".into(),
            timezone: "America/Sao_Paulo".into(),
            days: [true; 7],
            date: None,
        }
    }
}

/// Nomes curtos dos dias, de segunda a domingo.
pub const WEEKDAYS: [&str; 7] = ["Seg", "Ter", "Qua", "Qui", "Sex", "Sáb", "Dom"];

impl TimeTrigger {
    /// Hora do dia lida de "HH:MM[:SS]".
    pub fn parse_time(&self) -> Option<NaiveTime> {
        let t = self.time.trim();
        NaiveTime::parse_from_str(t, "%H:%M:%S")
            .or_else(|_| NaiveTime::parse_from_str(t, "%H:%M"))
            .ok()
    }

    pub fn parse_date(&self) -> Option<NaiveDate> {
        self.date
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .and_then(|d| {
                NaiveDate::parse_from_str(d, "%Y-%m-%d")
                    .or_else(|_| NaiveDate::parse_from_str(d, "%d/%m/%Y"))
                    .ok()
            })
    }

    /// Problema que impede a regra de disparar (para a interface avisar).
    pub fn problem(&self) -> Option<String> {
        if self.parse_time().is_none() {
            return Some("horário inválido (use HH:MM)".into());
        }
        if !timezone_is_valid(&self.timezone) {
            return Some(format!("fuso desconhecido: {}", self.timezone));
        }
        if self.date.as_deref().is_some_and(|d| !d.trim().is_empty()) && self.parse_date().is_none()
        {
            return Some("data inválida (use DD/MM/AAAA)".into());
        }
        if self.parse_date().is_none() && !self.days.iter().any(|d| *d) {
            return Some("escolha pelo menos um dia".into());
        }
        None
    }

    /// Próximo disparo depois de `now` (estritamente), em UTC.
    pub fn next_after(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let tz = self.timezone.trim();
        if tz.is_empty() {
            self.next_in(&Local, now)
        } else {
            self.next_in(&Tz::from_str(tz).ok()?, now)
        }
    }

    fn next_in<Z: TimeZone>(&self, zone: &Z, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let time = self.parse_time()?;
        // Data marcada: só ela (pode estar meses à frente).
        if let Some(date) = self.parse_date() {
            return resolve_local(zone, date.and_time(time)).filter(|at| *at > now);
        }
        let today = now.with_timezone(zone).date_naive();
        // De ontem (fusos/virada de dia) até uma semana e pouco à frente.
        for offset in -1..=8 {
            let date = today.checked_add_signed(ChronoDuration::days(offset))?;
            if !self.days[date.weekday().num_days_from_monday() as usize] {
                continue;
            }
            let Some(at) = resolve_local(zone, date.and_time(time)) else {
                continue;
            };
            if at > now {
                return Some(at);
            }
        }
        None
    }

    /// "hoje às 19:00:00 (em 2 h 05 min)", a partir de agora; `None` se não
    /// dispara mais (data passada) ou se há um problema.
    pub fn describe_next_from_now(&self) -> Option<String> {
        let now = Utc::now();
        self.next_after(now)
            .map(|t| describe_next_in(t, now, &self.timezone))
    }

    /// Dispara no intervalo `(after, until]`?
    pub fn fires_between(&self, after: DateTime<Utc>, until: DateTime<Utc>) -> bool {
        self.next_after(after).is_some_and(|t| t <= until)
    }

    /// "Seg a Sex às 19:00 (Brasília)", "25/12/2026 às 20:00 (Lisboa)".
    pub fn describe(&self) -> String {
        let when = match self.parse_date() {
            Some(d) => d.format("%d/%m/%Y").to_string(),
            None => describe_days(&self.days),
        };
        let tz = if self.timezone.trim().is_empty() {
            String::new()
        } else {
            let label = timezone_label(self.timezone.trim());
            let short = label.split(" (").next().unwrap_or(&label).to_owned();
            format!(" ({short})")
        };
        format!("{when} às {}{tz}", self.time.trim())
    }
}

/// Horário local → UTC. Na hora que se repete (fim do horário de verão) vale a
/// primeira; na que não existe (início), a mesma hora uma hora depois.
fn resolve_local<Z: TimeZone>(zone: &Z, local: NaiveDateTime) -> Option<DateTime<Utc>> {
    match zone.from_local_datetime(&local) {
        LocalResult::Single(t) => Some(t.with_timezone(&Utc)),
        LocalResult::Ambiguous(a, _) => Some(a.with_timezone(&Utc)),
        LocalResult::None => match zone.from_local_datetime(&(local + ChronoDuration::hours(1))) {
            LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => Some(t.with_timezone(&Utc)),
            LocalResult::None => None,
        },
    }
}

/// "Todo dia", "Seg a Sex", "Sáb e Dom", "Seg, Qua, Sex".
pub fn describe_days(days: &[bool; 7]) -> String {
    let on: Vec<usize> = (0..7).filter(|i| days[*i]).collect();
    match on.as_slice() {
        [] => "Nenhum dia".into(),
        [0, 1, 2, 3, 4, 5, 6] => "Todo dia".into(),
        [0, 1, 2, 3, 4] => "Seg a Sex".into(),
        [5, 6] => "Sáb e Dom".into(),
        [one] => weekday_name(*one).into(),
        many => {
            let names: Vec<&str> = many.iter().map(|i| WEEKDAYS[*i]).collect();
            match names.split_last() {
                Some((last, rest)) => format!("{} e {last}", rest.join(", ")),
                None => String::new(),
            }
        }
    }
}

fn weekday_name(i: usize) -> &'static str {
    [
        "Segunda", "Terça", "Quarta", "Quinta", "Sexta", "Sábado", "Domingo",
    ][i]
}

/// "hoje às 19:00 (em 2 h 05 min)", "sáb 07/12 às 18:55 (em 3 dias)" — no fuso
/// do computador, para o operador.
pub fn describe_next(next: DateTime<Utc>, now: DateTime<Utc>) -> String {
    describe_next_in(next, now, "")
}

/// Como [`describe_next`], no fuso da regra (IANA; vazio = o do computador).
/// Se o fuso da regra está com outro horário que o computador, diz qual:
/// "hoje às 20:00:00 (Lisboa) (em 2 h 05 min)".
pub fn describe_next_in(next: DateTime<Utc>, now: DateTime<Utc>, timezone: &str) -> String {
    let tz = timezone.trim();
    match Tz::from_str(tz).ok().filter(|_| !tz.is_empty()) {
        Some(zone) => {
            let differs = next.with_timezone(&zone).offset().fix()
                != next.with_timezone(&Local).offset().fix();
            let label = timezone_label(tz);
            let short = label.split(" (").next().unwrap_or(&label);
            describe_in(&zone, next, now, differs.then_some(short))
        }
        None => describe_in(&Local, next, now, None),
    }
}

fn describe_in<Z: TimeZone>(
    zone: &Z,
    next: DateTime<Utc>,
    now: DateTime<Utc>,
    zone_name: Option<&str>,
) -> String
where
    Z::Offset: std::fmt::Display,
{
    let local = next.with_timezone(zone);
    let today = now.with_timezone(zone).date_naive();
    let day = if local.date_naive() == today {
        "hoje".to_owned()
    } else if Some(local.date_naive()) == today.succ_opt() {
        "amanhã".to_owned()
    } else {
        let wd = match local.weekday() {
            Weekday::Mon => "seg",
            Weekday::Tue => "ter",
            Weekday::Wed => "qua",
            Weekday::Thu => "qui",
            Weekday::Fri => "sex",
            Weekday::Sat => "sáb",
            Weekday::Sun => "dom",
        };
        format!("{wd} {}", local.format("%d/%m"))
    };
    let secs = (next - now).num_seconds().max(0);
    let left = if secs < 60 {
        format!("{secs} s")
    } else if secs < 3600 {
        format!("{} min", secs / 60)
    } else if secs < 48 * 3600 {
        format!("{} h {:02} min", secs / 3600, (secs % 3600) / 60)
    } else {
        format!("{} dias", secs / 86_400)
    };
    let zone = zone_name.map(|z| format!(" ({z})")).unwrap_or_default();
    format!("{day} às {}{zone} (em {left})", local.format("%H:%M:%S"))
}

/// Um passo da regra: espera `delay_secs` e faz a ação.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    /// Espera antes desta ação (depois da anterior), em segundos.
    pub delay_secs: f32,
    pub action: Action,
}

impl Default for Step {
    fn default() -> Self {
        Self {
            delay_secs: 0.0,
            action: Action::IniciarTransmissao {
                destination: String::new(),
            },
        }
    }
}

/// Como a entrada vai para o Output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TakeMode {
    /// Corte seco.
    Corte,
    /// A transição do Quick Play.
    #[default]
    QuickPlay,
    /// Um dos 4 botões de transição (1 a 4).
    Botao(u8),
}

impl TakeMode {
    /// " (corte)", "" (Quick Play), " (transição 2)".
    pub fn suffix(self) -> String {
        match self {
            Self::Corte => " (corte)".to_owned(),
            Self::QuickPlay => String::new(),
            Self::Botao(n) => format!(" (transição {n})"),
        }
    }
}

/// O que a Tela cheia passa a mostrar (ação "Trocar a tela cheia").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TelaCheiaMostra {
    #[default]
    Output,
    Preview,
    MultiView,
    /// A saída vertical 9:16.
    Vertical,
    /// Uma entrada, pelo nome.
    Entrada,
    /// Fecha a tela cheia.
    Fechar,
}

impl TelaCheiaMostra {
    pub const ALL: [Self; 6] = [
        Self::Output,
        Self::Preview,
        Self::MultiView,
        Self::Vertical,
        Self::Entrada,
        Self::Fechar,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Output => "Output",
            Self::Preview => "Preview",
            Self::MultiView => "MultiView",
            Self::Vertical => "Vertical 9:16",
            Self::Entrada => "Uma entrada",
            Self::Fechar => "Fechar a tela cheia",
        }
    }
}

/// Método da ação "Chamar API".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum HttpMethod {
    #[default]
    Post,
    Get,
    Put,
    Delete,
}

impl HttpMethod {
    pub const ALL: [Self; 4] = [Self::Post, Self::Get, Self::Put, Self::Delete];

    pub fn label(self) -> &'static str {
        match self {
            Self::Post => "POST",
            Self::Get => "GET",
            Self::Put => "PUT",
            Self::Delete => "DELETE",
        }
    }

    /// Leva corpo (JSON ou texto).
    pub fn has_body(self) -> bool {
        matches!(self, Self::Post | Self::Put)
    }
}

/// Endereço para mostrar e registrar: sem `?…`/`#…` (onde vão chaves como
/// `?key=`) nem usuário e senha. Ex.: `http://192.168.1.22:8787/live/1/end`.
pub fn safe_url(url: &str) -> String {
    let url = url.trim();
    let url = url.split(['?', '#']).next().unwrap_or_default();
    let (scheme, rest) = match url.split_once("://") {
        Some((scheme, rest)) => (Some(scheme), rest),
        None => (None, url),
    };
    let (host, path) = match rest.find('/') {
        Some(i) => rest.split_at(i),
        None => (rest, ""),
    };
    let host = host.rsplit('@').next().unwrap_or(host);
    match scheme {
        Some(scheme) => format!("{scheme}://{host}{path}"),
        None => format!("{host}{path}"),
    }
}

/// O que a regra faz.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Action {
    /// Inicia a transmissão: um destino pelo nome ou, vazio, todos os habilitados.
    IniciarTransmissao {
        #[serde(default)]
        destination: String,
    },
    /// Para um destino pelo nome ou, vazio, todos.
    PararTransmissao {
        #[serde(default)]
        destination: String,
    },
    IniciarGravacao,
    PararGravacao,
    IniciarMultiCorder,
    PararMultiCorder,
    /// Liga a Externa: uma saída NDI/SDI pelo nome (mesmo com outras já no ar)
    /// ou, vazio, as marcadas.
    IniciarExterna {
        #[serde(default)]
        saida: String,
    },
    /// Desliga uma saída da Externa pelo nome ou, vazio, todas.
    PararExterna {
        #[serde(default)]
        saida: String,
    },
    /// Leva a entrada ao Output.
    Output {
        input: String,
        #[serde(default)]
        mode: TakeMode,
    },
    /// Põe a entrada no Preview.
    Preview {
        input: String,
    },
    /// Liga a entrada na camada de overlay (1 a 4).
    OverlayLigar {
        channel: u8,
        input: String,
    },
    /// Tira a camada de overlay (1 a 4).
    OverlayDesligar {
        channel: u8,
    },
    OverlayDesligarTodas,
    Play {
        input: String,
    },
    Pausar {
        input: String,
    },
    VoltarAoInicio {
        input: String,
    },
    /// Escolhe a PlayList pelo nome e a inicia do primeiro item (nome vazio:
    /// a que estiver escolhida).
    PlayListIniciar {
        #[serde(default)]
        name: String,
    },
    /// Só escolhe a PlayList pelo nome (fica pronta: o botão PlayList a toca).
    PlayListEscolher {
        #[serde(default)]
        name: String,
    },
    PlayListParar,
    PlayListProximo,
    /// Liga/desliga o Fade To Black.
    FadeToBlack,
    /// Copia os arquivos da gravação que acabou de terminar para uma pasta
    /// (local ou de rede, ex.: `\\servidor\videos`).
    CopiarArquivos {
        #[serde(default)]
        pasta: String,
    },
    /// Liga a saída vertical 9:16.
    VerticalLigar,
    /// Desliga a saída vertical (para os destinos 9:16 e a gravação vertical).
    VerticalDesligar,
    /// Troca o modelo da vertical (vale na hora, mesmo no ar).
    VerticalModelo {
        #[serde(default)]
        modelo: crate::vertical::VerticalModel,
    },
    /// Volta o vídeo ao início, dá play e leva ao Output.
    TocarNoOutput {
        #[serde(default)]
        input: String,
        #[serde(default)]
        mode: TakeMode,
    },
    /// Troca o que a Tela cheia mostra (abre no monitor já escolhido) ou a fecha.
    TelaCheia {
        #[serde(default)]
        mostrar: TelaCheiaMostra,
        /// Entrada, quando `mostrar` é [`TelaCheiaMostra::Entrada`].
        #[serde(default)]
        input: String,
    },
    /// Chama a API de outro programa (encoder, playout, Companion…) por um
    /// endereço HTTP. A chave vai no cabeçalho (ou no `?key=` do endereço) e
    /// nunca no registro.
    ChamarApi {
        #[serde(default)]
        metodo: HttpMethod,
        #[serde(default)]
        url: String,
        /// Nome de um cabeçalho extra (ex.: `X-Live-Key`); vazio = nenhum.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        cabecalho: String,
        /// Valor do cabeçalho (costuma ser a chave: fica escondido na tela).
        #[serde(default, skip_serializing_if = "String::is_empty")]
        valor: String,
        /// Corpo do POST/PUT (JSON ou texto); vazio = sem corpo.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        corpo: String,
    },
    /// Liga o "Ouvir no computador" (fones/caixas do operador).
    OuvirLigar,
    /// Desliga o "Ouvir no computador" (transmissão e gravação seguem com som).
    OuvirDesligar,
}

impl Action {
    /// Rótulos na ordem de [`Action::kind_index`].
    pub const KINDS: &'static [&'static str] = &[
        "Iniciar transmissão",
        "Parar transmissão",
        "Iniciar gravação",
        "Parar gravação",
        "Iniciar MultiCorder",
        "Parar MultiCorder",
        "Ligar Externa (NDI/SDI)",
        "Desligar Externa",
        "Levar entrada ao Output",
        "Pôr entrada no Preview",
        "Ligar overlay",
        "Tirar overlay",
        "Tirar todos os overlays",
        "Play na entrada",
        "Pausar entrada",
        "Voltar ao início",
        "Iniciar PlayList",
        "Deixar PlayList pronta",
        "Parar PlayList",
        "Próximo da PlayList",
        "Fade To Black",
        "Copiar os arquivos da gravação",
        "Ligar a saída vertical (9:16)",
        "Desligar a saída vertical",
        "Trocar o modelo da vertical",
        "Tocar vídeo do início no Output",
        "Trocar o que a tela cheia mostra",
        "Chamar API (endereço HTTP)",
        "Ligar Ouvir no computador",
        "Desligar Ouvir no computador",
    ];

    pub fn kind_index(&self) -> usize {
        match self {
            Self::IniciarTransmissao { .. } => 0,
            Self::PararTransmissao { .. } => 1,
            Self::IniciarGravacao => 2,
            Self::PararGravacao => 3,
            Self::IniciarMultiCorder => 4,
            Self::PararMultiCorder => 5,
            Self::IniciarExterna { .. } => 6,
            Self::PararExterna { .. } => 7,
            Self::Output { .. } => 8,
            Self::Preview { .. } => 9,
            Self::OverlayLigar { .. } => 10,
            Self::OverlayDesligar { .. } => 11,
            Self::OverlayDesligarTodas => 12,
            Self::Play { .. } => 13,
            Self::Pausar { .. } => 14,
            Self::VoltarAoInicio { .. } => 15,
            Self::PlayListIniciar { .. } => 16,
            Self::PlayListEscolher { .. } => 17,
            Self::PlayListParar => 18,
            Self::PlayListProximo => 19,
            Self::FadeToBlack => 20,
            Self::CopiarArquivos { .. } => 21,
            Self::VerticalLigar => 22,
            Self::VerticalDesligar => 23,
            Self::VerticalModelo { .. } => 24,
            Self::TocarNoOutput { .. } => 25,
            Self::TelaCheia { .. } => 26,
            Self::ChamarApi { .. } => 27,
            Self::OuvirLigar => 28,
            Self::OuvirDesligar => 29,
        }
    }

    /// Entrada citada pela ação.
    pub fn input(&self) -> Option<&str> {
        match self {
            Self::Output { input, .. }
            | Self::TocarNoOutput { input, .. }
            | Self::Preview { input }
            | Self::OverlayLigar { input, .. }
            | Self::Play { input }
            | Self::Pausar { input }
            | Self::VoltarAoInicio { input } => Some(input),
            Self::TelaCheia {
                mostrar: TelaCheiaMostra::Entrada,
                input,
            } => Some(input),
            _ => None,
        }
    }

    /// Saída da Externa citada pela ação (vazio = as marcadas / todas).
    pub fn external_output(&self) -> Option<&str> {
        match self {
            Self::IniciarExterna { saida } | Self::PararExterna { saida } => Some(saida),
            _ => None,
        }
    }

    /// Destino de transmissão citado pela ação (vazio = todos).
    pub fn destination(&self) -> Option<&str> {
        match self {
            Self::IniciarTransmissao { destination } | Self::PararTransmissao { destination } => {
                Some(destination)
            }
            _ => None,
        }
    }

    /// PlayList citada pela ação (pelo nome).
    pub fn playlist(&self) -> Option<&str> {
        match self {
            Self::PlayListIniciar { name } | Self::PlayListEscolher { name } => Some(name),
            _ => None,
        }
    }

    /// Camada citada pela ação (1 a 4).
    pub fn channel(&self) -> Option<u8> {
        match self {
            Self::OverlayLigar { channel, .. } | Self::OverlayDesligar { channel } => {
                Some(*channel)
            }
            _ => None,
        }
    }

    /// Ação do tipo `index`, mantendo entrada e camada quando dá.
    pub fn with_kind(&self, index: usize) -> Self {
        let input = self.input().unwrap_or_default().to_owned();
        let channel = self.channel().unwrap_or(1);
        let destination = self.destination().unwrap_or_default().to_owned();
        match index {
            0 => Self::IniciarTransmissao { destination },
            1 => Self::PararTransmissao { destination },
            2 => Self::IniciarGravacao,
            3 => Self::PararGravacao,
            4 => Self::IniciarMultiCorder,
            5 => Self::PararMultiCorder,
            6 => Self::IniciarExterna {
                saida: self.external_output().unwrap_or_default().to_owned(),
            },
            7 => Self::PararExterna {
                saida: self.external_output().unwrap_or_default().to_owned(),
            },
            8 => Self::Output {
                input,
                mode: TakeMode::default(),
            },
            9 => Self::Preview { input },
            10 => Self::OverlayLigar { channel, input },
            11 => Self::OverlayDesligar { channel },
            12 => Self::OverlayDesligarTodas,
            13 => Self::Play { input },
            14 => Self::Pausar { input },
            15 => Self::VoltarAoInicio { input },
            16 => Self::PlayListIniciar {
                name: self.playlist().unwrap_or_default().to_owned(),
            },
            17 => Self::PlayListEscolher {
                name: self.playlist().unwrap_or_default().to_owned(),
            },
            18 => Self::PlayListParar,
            19 => Self::PlayListProximo,
            21 => Self::CopiarArquivos {
                pasta: String::new(),
            },
            22 => Self::VerticalLigar,
            23 => Self::VerticalDesligar,
            24 => Self::VerticalModelo {
                modelo: crate::vertical::VerticalModel::default(),
            },
            25 => Self::TocarNoOutput {
                input,
                mode: TakeMode::default(),
            },
            26 => Self::TelaCheia {
                mostrar: if input.is_empty() {
                    TelaCheiaMostra::Output
                } else {
                    TelaCheiaMostra::Entrada
                },
                input,
            },
            27 => Self::ChamarApi {
                metodo: HttpMethod::default(),
                url: String::new(),
                cabecalho: String::new(),
                valor: String::new(),
                corpo: String::new(),
            },
            28 => Self::OuvirLigar,
            29 => Self::OuvirDesligar,
            _ => Self::FadeToBlack,
        }
    }

    /// Frase curta: "Ligar overlay 1 com Terço inferior".
    pub fn describe(&self) -> String {
        match self {
            Self::IniciarTransmissao { destination } if !destination.trim().is_empty() => {
                format!("Iniciar transmissão: {destination}")
            }
            Self::PararTransmissao { destination } if !destination.trim().is_empty() => {
                format!("Parar transmissão: {destination}")
            }
            Self::IniciarExterna { saida } if !saida.trim().is_empty() => {
                format!("Ligar a saída externa {saida}")
            }
            Self::PararExterna { saida } if !saida.trim().is_empty() => {
                format!("Desligar a saída externa {saida}")
            }
            Self::Output { input, mode } => {
                format!("{} no Output{}", or_any(input), mode.suffix())
            }
            Self::TocarNoOutput { input, mode } => {
                format!(
                    "Tocar {} do início no Output{}",
                    or_any(input),
                    mode.suffix()
                )
            }
            Self::Preview { input } => format!("{} no Preview", or_any(input)),
            Self::OverlayLigar { channel, input } => {
                format!("Ligar overlay {channel} com {}", or_any(input))
            }
            Self::OverlayDesligar { channel } => format!("Tirar overlay {channel}"),
            Self::Play { input } => format!("Play em {}", or_any(input)),
            Self::Pausar { input } => format!("Pausar {}", or_any(input)),
            Self::VoltarAoInicio { input } => format!("{} volta ao início", or_any(input)),
            Self::PlayListIniciar { name } if !name.trim().is_empty() => {
                format!("Iniciar a PlayList {name}")
            }
            Self::CopiarArquivos { pasta } => {
                if pasta.trim().is_empty() {
                    "Copiar os arquivos da gravação (escolha a pasta)".into()
                } else {
                    format!("Copiar os arquivos para {pasta}")
                }
            }
            Self::PlayListEscolher { name } => {
                format!("Deixar a PlayList {} pronta", or_any(name))
            }
            Self::VerticalModelo { modelo } => format!("Vertical no modelo {}", modelo.label()),
            Self::TelaCheia { mostrar, input } => match mostrar {
                TelaCheiaMostra::Fechar => "Fechar a tela cheia".into(),
                TelaCheiaMostra::Entrada => format!("Tela cheia: {}", or_any(input)),
                other => format!("Tela cheia: {}", other.label()),
            },
            Self::ChamarApi { metodo, url, .. } if !url.trim().is_empty() => {
                format!("Chamar {} {}", metodo.label(), safe_url(url))
            }
            Self::ChamarApi { .. } => "Chamar API (informe o endereço)".into(),
            other => Self::KINDS[other.kind_index()].to_owned(),
        }
    }
}

impl AutomationRule {
    /// "Seg a Sex às 19:00 (Brasília) → Iniciar transmissão, +2 ações".
    pub fn summary(&self) -> String {
        let first = self
            .steps
            .first()
            .map(|s| s.action.describe())
            .unwrap_or_else(|| "nada".into());
        let more = self.steps.len().saturating_sub(1);
        let more = if more > 0 {
            format!(", +{more}")
        } else {
            String::new()
        };
        match &self.trigger {
            Trigger::Horario(t) => format!("{} → {first}{more}", t.describe()),
            other => format!("Quando {} → {first}{more}", other.describe()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s)
            .expect("data")
            .with_timezone(&Utc)
    }

    fn at(time: &str, tz: &str) -> TimeTrigger {
        TimeTrigger {
            time: time.into(),
            timezone: tz.into(),
            ..TimeTrigger::default()
        }
    }

    #[test]
    fn next_fire_is_shown_in_the_rule_timezone() {
        let now = Utc.with_ymd_and_hms(2026, 12, 16, 0, 0, 0).unwrap();
        let next = Utc.with_ymd_and_hms(2026, 12, 16, 11, 0, 0).unwrap();
        // Tóquio (UTC+9): 20:00 do mesmo dia lá.
        let text = describe_next_in(next, now, "Asia/Tokyo");
        assert!(text.starts_with("hoje às 20:00:00"), "{text}");
        assert!(text.ends_with("(em 11 h 00 min)"), "{text}");
        if Local
            .offset_from_utc_datetime(&next.naive_utc())
            .fix()
            .local_minus_utc()
            != 9 * 3600
        {
            assert!(text.contains("(Tóquio)"), "{text}");
        }
        // Fuso vazio ou desconhecido: o do computador, sem nome.
        assert!(!describe_next_in(next, now, "").contains("(Tóquio)"));
        assert!(!describe_next_in(next, now, "Lugar/Nenhum").contains('/'));
    }

    #[test]
    fn api_call_never_shows_the_key() {
        assert_eq!(
            safe_url(" http://192.168.1.22:8787/live/1/extend?key=SEGREDO&minutes=30 "),
            "http://192.168.1.22:8787/live/1/extend"
        );
        assert_eq!(
            safe_url("https://usuario:senha@api.exemplo.com/x#frag"),
            "https://api.exemplo.com/x"
        );
        assert_eq!(safe_url("exemplo.com?token=1"), "exemplo.com");
        let action = Action::ChamarApi {
            metodo: HttpMethod::Post,
            url: "http://192.168.1.22:8787/live/1/end?key=SEGREDO".into(),
            cabecalho: "X-Live-Key".into(),
            valor: "SEGREDO".into(),
            corpo: String::new(),
        };
        assert_eq!(
            action.describe(),
            "Chamar POST http://192.168.1.22:8787/live/1/end"
        );
        assert_eq!(action.with_kind(27).kind_index(), 27);
        // Arquivo: sem os campos vazios e o método em maiúsculas.
        let text = toml::to_string(&Step {
            delay_secs: 0.0,
            action: Action::ChamarApi {
                metodo: HttpMethod::Get,
                url: "http://a/b".into(),
                cabecalho: String::new(),
                valor: String::new(),
                corpo: String::new(),
            },
        })
        .expect("toml");
        assert!(text.contains("metodo = \"GET\""), "{text}");
        assert!(!text.contains("corpo"), "{text}");
        let back: Step = toml::from_str(&text).expect("ler");
        assert_eq!(back.action.kind_index(), 27);
    }

    #[test]
    fn listen_on_computer_actions() {
        assert_eq!(
            Action::OuvirDesligar.describe(),
            "Desligar Ouvir no computador"
        );
        assert_eq!(Action::OuvirLigar.describe(), "Ligar Ouvir no computador");
        let text = toml::to_string(&Step {
            delay_secs: 0.0,
            action: Action::OuvirDesligar,
        })
        .expect("toml");
        assert!(text.contains("tipo = \"ouvir_desligar\""), "{text}");
        let back: Step = toml::from_str(&text).expect("ler");
        assert_eq!(back.action, Action::OuvirDesligar);
    }

    #[test]
    fn next_time_in_brasilia_and_lisbon() {
        // 02/12/2026 15:00 UTC = 12:00 em Brasília (UTC−3).
        let now = utc("2026-12-02T15:00:00Z");
        let t = at("19:00", "America/Sao_Paulo");
        assert_eq!(t.next_after(now), Some(utc("2026-12-02T22:00:00Z")));
        // Lisboa no inverno = UTC: 19:00 → 19:00 UTC.
        let t = at("19:00", "Europe/Lisbon");
        assert_eq!(t.next_after(now), Some(utc("2026-12-02T19:00:00Z")));
        // Já passou hoje: amanhã.
        let t = at("10:00", "America/Sao_Paulo");
        assert_eq!(t.next_after(now), Some(utc("2026-12-03T13:00:00Z")));
    }

    #[test]
    fn days_of_week_and_single_date() {
        // 02/12/2026 é quarta-feira.
        let now = utc("2026-12-02T15:00:00Z");
        let mut t = at("18:55", "America/Sao_Paulo");
        t.days = [false, false, false, false, false, false, true]; // só domingo
        assert_eq!(t.next_after(now), Some(utc("2026-12-06T21:55:00Z")));
        assert_eq!(t.describe(), "Domingo às 18:55 (Brasília)");
        t.date = Some("25/12/2026".into());
        assert_eq!(t.next_after(now), Some(utc("2026-12-25T21:55:00Z")));
        assert_eq!(t.describe(), "25/12/2026 às 18:55 (Brasília)");
        // Data que já passou: nunca mais.
        t.date = Some("2026-12-01".into());
        assert_eq!(t.next_after(now), None);
    }

    #[test]
    fn daylight_saving_in_new_york() {
        // Nova York: verão UTC−4, inverno UTC−5.
        let t = at("20:00", "America/New_York");
        assert_eq!(
            t.next_after(utc("2026-07-01T12:00:00Z")),
            Some(utc("2026-07-02T00:00:00Z"))
        );
        assert_eq!(
            t.next_after(utc("2026-12-02T12:00:00Z")),
            Some(utc("2026-12-03T01:00:00Z"))
        );
        // 02:30 não existe no dia que o relógio adianta (08/03/2026): vira 03:30.
        let mut gap = at("02:30", "America/New_York");
        gap.date = Some("2026-03-08".into());
        assert_eq!(
            gap.next_after(utc("2026-03-07T12:00:00Z")),
            Some(utc("2026-03-08T07:30:00Z"))
        );
    }

    #[test]
    fn fires_only_once_in_the_window() {
        let t = at("19:00:00", "UTC");
        let before = utc("2026-12-02T18:59:59.900Z");
        let after = utc("2026-12-02T19:00:00.050Z");
        assert!(t.fires_between(before, after));
        assert!(!t.fires_between(after, utc("2026-12-02T19:00:01Z")));
        assert!(!t.fires_between(utc("2026-12-02T18:00:00Z"), before));
    }

    #[test]
    fn problems_are_explained() {
        assert_eq!(
            at("25:00", "UTC").problem().as_deref(),
            Some("horário inválido (use HH:MM)")
        );
        assert!(
            at("19:00", "Marte/Olimpo")
                .problem()
                .unwrap_or_default()
                .contains("fuso")
        );
        let mut t = at("19:00", "");
        assert_eq!(t.problem(), None);
        t.days = [false; 7];
        assert_eq!(t.problem().as_deref(), Some("escolha pelo menos um dia"));
    }

    #[test]
    fn describes_rules_for_the_operator() {
        assert_eq!(
            describe_days(&[true, true, true, true, true, false, false]),
            "Seg a Sex"
        );
        assert_eq!(
            describe_days(&[true, false, true, false, true, false, false]),
            "Seg, Qua e Sex"
        );
        let rule = AutomationRule {
            trigger: Trigger::EntrouNoAr {
                input: "Câmera 2".into(),
            },
            steps: vec![
                Step {
                    delay_secs: 0.0,
                    action: Action::OverlayLigar {
                        channel: 1,
                        input: "Terço inferior".into(),
                    },
                },
                Step {
                    delay_secs: 8.0,
                    action: Action::OverlayDesligar { channel: 1 },
                },
            ],
            ..AutomationRule::default()
        };
        assert_eq!(
            rule.summary(),
            "Quando Câmera 2 entrou no Output → Ligar overlay 1 com Terço inferior, +1"
        );
        let daily = AutomationRule::default();
        assert_eq!(
            daily.summary(),
            "Todo dia às 19:00 (Brasília) → Iniciar transmissão"
        );
        // Trocar o tipo mantém a entrada.
        assert_eq!(
            rule.trigger.with_kind(3),
            Trigger::VideoTerminou {
                input: "Câmera 2".into()
            }
        );
        assert_eq!(
            rule.steps[0].action.with_kind(13),
            Action::Play {
                input: "Terço inferior".into()
            }
        );
        for (i, label) in Action::KINDS.iter().enumerate() {
            assert_eq!(
                Action::IniciarTransmissao {
                    destination: String::new()
                }
                .with_kind(i)
                .kind_index(),
                i,
                "{label}"
            );
        }
        for i in 0..Trigger::KINDS.len() {
            assert_eq!(Trigger::default().with_kind(i).kind_index(), i);
        }
        // Tela cheia: com entrada, já vem em "Uma entrada".
        assert_eq!(
            rule.steps[0].action.with_kind(26),
            Action::TelaCheia {
                mostrar: TelaCheiaMostra::Entrada,
                input: "Terço inferior".into()
            }
        );
        assert_eq!(
            Action::TelaCheia {
                mostrar: TelaCheiaMostra::MultiView,
                input: String::new()
            }
            .describe(),
            "Tela cheia: MultiView"
        );
    }

    #[test]
    fn rules_round_trip_in_toml() {
        let settings = AutomationSettings {
            enabled: true,
            rules: vec![AutomationRule {
                id: 1,
                name: "Culto".into(),
                trigger: Trigger::Horario(TimeTrigger::default()),
                steps: vec![
                    Step::default(),
                    Step {
                        delay_secs: 5.0,
                        action: Action::Output {
                            input: "Câmera 1".into(),
                            mode: TakeMode::Botao(2),
                        },
                    },
                ],
                ..AutomationRule::default()
            }],
        };
        let text = toml::to_string_pretty(&settings).expect("toml");
        let back: AutomationSettings = toml::from_str(&text).expect("ler");
        assert_eq!(back, settings);
    }

    #[test]
    fn rules_follow_destination_names() {
        let mut a = AutomationSettings {
            enabled: true,
            rules: vec![AutomationRule {
                id: 1,
                steps: vec![
                    Step {
                        delay_secs: 0.0,
                        action: Action::IniciarTransmissao {
                            destination: "Destino 1".into(),
                        },
                    },
                    Step {
                        delay_secs: 0.0,
                        action: Action::PararTransmissao {
                            destination: "Instagram".into(),
                        },
                    },
                ],
                ..AutomationRule::default()
            }],
        };
        let names = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        // Destino 1 ganhou nome; o 2 foi renomeado.
        let before = names(&["Destino 1", "Instagram"]);
        let after = names(&["YouTube da igreja", "Instagram da igreja"]);
        assert!(a.sync_destination_names(&before, &after));
        assert_eq!(
            a.rules[0].steps[0].action.destination(),
            Some("YouTube da igreja")
        );
        assert_eq!(
            a.rules[0].steps[1].action.destination(),
            Some("Instagram da igreja")
        );
        // Nada mudou: nada a fazer.
        assert!(!a.sync_destination_names(&after, &after));
        assert_eq!(destination_number(" Destino 3 "), Some(2));
        assert_eq!(destination_number("Destino 0"), None);
        assert_eq!(destination_number("YouTube"), None);
    }

    #[test]
    fn copy_rule_keeps_the_network_path() {
        let rule = AutomationRule {
            id: 2,
            name: "Cópia para o NAS".into(),
            trigger: Trigger::GravacaoTerminou {
                origem: RecordingOrigin::MultiCorder,
            },
            steps: vec![Step {
                delay_secs: 0.0,
                action: Action::CopiarArquivos {
                    pasta: r"\\nas-igreja\videos\cultos".into(),
                },
            }],
            ..AutomationRule::default()
        };
        let settings = AutomationSettings {
            enabled: true,
            rules: vec![rule],
        };
        let text = toml::to_string_pretty(&settings).expect("toml");
        let back: AutomationSettings = toml::from_str(&text).expect("ler");
        assert_eq!(back, settings);
        assert_eq!(
            back.rules[0].summary(),
            r"Quando o MultiCorder parou (arquivos prontos) → Copiar os arquivos para \\nas-igreja\videos\cultos"
        );
        // Sem a origem (escrito à mão): qualquer gravação.
        let t: Trigger = toml::from_str(r#"tipo = "gravacao_terminou""#).expect("ler");
        assert_eq!(
            t,
            Trigger::GravacaoTerminou {
                origem: RecordingOrigin::Qualquer
            }
        );
        // Regras antigas "Gravação parou" abrem como "Gravação parou (arquivos prontos)".
        let t: Trigger = toml::from_str(r#"tipo = "gravacao_parou""#).expect("ler");
        assert_eq!(
            t,
            Trigger::GravacaoTerminou {
                origem: RecordingOrigin::Qualquer
            }
        );
        assert!(RecordingOrigin::Qualquer.accepts(RecordingOrigin::Gravacao));
        assert!(!RecordingOrigin::MultiCorder.accepts(RecordingOrigin::Gravacao));
    }

    #[test]
    fn external_output_by_name() {
        // Regras antigas (sem saída) continuam ligando as marcadas.
        let a: Action = toml::from_str(r#"tipo = "iniciar_externa""#).expect("ler");
        assert_eq!(
            a,
            Action::IniciarExterna {
                saida: String::new()
            }
        );
        assert_eq!(a.describe(), "Ligar Externa (NDI/SDI)");
        let a: Action = toml::from_str("tipo = \"parar_externa\"\nsaida = \"NDI 2\"").expect("ler");
        assert_eq!(a.external_output(), Some("NDI 2"));
        assert_eq!(a.describe(), "Desligar a saída externa NDI 2");
        // Trocar o tipo da ação no editor mantém a saída escolhida.
        assert_eq!(
            a.with_kind(6),
            Action::IniciarExterna {
                saida: "NDI 2".into()
            }
        );
    }
}
