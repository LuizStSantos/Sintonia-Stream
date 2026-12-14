//! Comandos da API própria (em português) e a execução deles na engine.
//!
//! É o núcleo da API: o JSON/WebSocket chega aqui direto e a camada de
//! compatibilidade com o vMix (`crate::vmix`) só traduz os nomes dela para
//! estes comandos. Recurso novo na API = variante nova aqui (+ `COMANDOS`).

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::Value;
use sintonia_core::InputId;
use sintonia_core::overlay::OVERLAY_CHANNELS;
use sintonia_core::transition::{TransitionConfig, TransitionKind};
use sintonia_engine::Engine;

/// Qual entrada: pelo número (como na tela), pela chave (`input-7`, não muda
/// quando a ordem muda) ou pelo nome. Sem entrada, vale a do Preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entrada {
    Numero(usize),
    Chave(InputId),
    Nome(String),
}

impl Entrada {
    /// "2" → número; "input-7" → chave; o resto → nome.
    pub fn ler(texto: &str) -> Option<Self> {
        let t = texto.trim();
        if t.is_empty() {
            return None;
        }
        if let Ok(n) = t.parse::<usize>() {
            return Some(Self::Numero(n));
        }
        if let Some(raw) = t.strip_prefix("input-").and_then(|r| r.parse::<u64>().ok()) {
            return Some(Self::Chave(InputId::from_raw(raw)));
        }
        Some(Self::Nome(t.to_owned()))
    }

    pub(crate) fn achar(&self, engine: &Engine) -> Result<InputId, String> {
        let found = match self {
            Self::Numero(n) => engine.input_by_number(*n),
            Self::Chave(id) => engine.inputs().iter().find(|i| i.id == *id).map(|i| i.id),
            Self::Nome(nome) => engine.input_by_title(nome),
        };
        found.ok_or_else(|| match self {
            Self::Numero(n) => format!("não há entrada {n}"),
            Self::Chave(id) => format!("não há entrada com a chave {id}"),
            Self::Nome(nome) => format!("não há entrada chamada \"{nome}\""),
        })
    }
}

/// Valor em % (0–200) ou um ajuste relativo ("+10", "-10").
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ajuste {
    Valor(f32),
    Mais(f32),
}

impl Ajuste {
    /// "80" → 80 %; "+10"/"+=10" → +10; "-10"/"-=10" → −10.
    pub fn ler(texto: &str) -> Option<Self> {
        let t = texto.trim().replace(',', ".");
        if let Some(rest) = t.strip_prefix("+=").or_else(|| t.strip_prefix('+')) {
            return rest.trim().parse().ok().map(Self::Mais);
        }
        if let Some(rest) = t.strip_prefix("-=") {
            return rest.trim().parse::<f32>().ok().map(|v| Self::Mais(-v));
        }
        let v: f32 = t.parse().ok()?;
        Some(if t.starts_with('-') {
            Self::Mais(v)
        } else {
            Self::Valor(v)
        })
    }

    /// Novo valor (fração: 1.0 = 100 %), de 0 a 2.
    fn aplicar(self, atual: f32) -> f32 {
        let pct = match self {
            Self::Valor(v) => v,
            Self::Mais(d) => atual * 100.0 + d,
        };
        (pct / 100.0).clamp(0.0, 2.0)
    }
}

/// Destino de transmissão: posição (0 = Destino 1) ou nome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destino {
    Indice(usize),
    Nome(String),
}

/// Um comando da API.
#[derive(Debug, Clone, PartialEq)]
pub enum Comando {
    /// Corta o Preview para o Output (ou a entrada dada, direto).
    Corte {
        entrada: Option<Entrada>,
    },
    /// Transição com efeito e duração (ou a entrada dada vai para o Preview antes).
    Transicao {
        efeito: TransitionKind,
        duracao_ms: Option<u32>,
        entrada: Option<Entrada>,
    },
    /// Botão Quick Play (a entrada dada vai para o Preview antes).
    QuickPlay {
        entrada: Option<Entrada>,
    },
    /// Botões de transição 1–4.
    BotaoTransicao(usize),
    FadeToBlack,
    /// T-bar: 0 = parada, 1 = transição completa.
    TBar(f32),
    Preview(Entrada),
    PreviewProxima,
    PreviewAnterior,
    /// Camadas de overlay 1–4.
    OverlayEntra {
        camada: usize,
        entrada: Entrada,
    },
    OverlaySai {
        camada: usize,
    },
    OverlayAlterna {
        camada: usize,
        entrada: Entrada,
    },
    OverlayPreview {
        camada: usize,
        entrada: Entrada,
    },
    OverlaysSaem,
    Tocar(Option<Entrada>),
    Pausar(Option<Entrada>),
    TocarPausar(Option<Entrada>),
    Reiniciar(Option<Entrada>),
    Posicao {
        entrada: Option<Entrada>,
        ms: u64,
    },
    /// `None` = alterna.
    Loop {
        entrada: Option<Entrada>,
        ligado: Option<bool>,
    },
    Volume {
        entrada: Option<Entrada>,
        ajuste: Ajuste,
    },
    Mudo {
        entrada: Option<Entrada>,
        ligado: Option<bool>,
    },
    MasterVolume(Ajuste),
    MasterMudo(Option<bool>),
    Gravar(Option<bool>),
    Transmitir {
        ligado: Option<bool>,
        destino: Option<Destino>,
    },
    MultiCorder(Option<bool>),
    /// A Externa inteira ou, com `saida`, só aquela saída NDI/SDI (pelo nome).
    Externa {
        ligado: Option<bool>,
        saida: Option<String>,
    },
    PlaylistIniciar(Option<String>),
    PlaylistParar,
    PlaylistProximo,
    PlaylistAnterior,
    PlaylistEscolher(String),
    /// Texto de um campo `{nome}` de um título.
    Texto {
        entrada: Option<Entrada>,
        campo: String,
        valor: String,
    },
    /// Entrada Navegador: abrir um endereço, voltar, avançar ou recarregar.
    Navegador {
        entrada: Option<Entrada>,
        acao: AcaoNavegador,
    },
}

/// O que fazer na página da entrada Navegador.
#[derive(Debug, Clone, PartialEq)]
pub enum AcaoNavegador {
    Abrir(Endereco),
    Voltar,
    Avancar,
    Recarregar,
}

/// Endereço de página. No log aparece só o site: o caminho pode ter tokens
/// (painéis, gráficos, chats).
#[derive(Clone, PartialEq, Eq)]
pub struct Endereco(pub String);

impl std::fmt::Debug for Endereco {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let sem_protocolo = self.0.split_once("://").map_or(self.0.as_str(), |(_, r)| r);
        let site = sem_protocolo
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default();
        let site = site.rsplit_once('@').map_or(site, |(_, h)| h);
        write!(f, "Endereco({site:?})")
    }
}

/// Os comandos, para `/api/v1/comandos` e a documentação: (nome, o que faz,
/// parâmetros).
pub const COMANDOS: &[(&str, &str, &str)] = &[
    (
        "corte",
        "Corta o Preview para o Output (ou a entrada, direto).",
        "entrada?",
    ),
    (
        "transicao",
        "Transição para o Output (a entrada vai para o Preview antes).",
        "efeito (corte|fade|wipe|slide|zoom), duracao_ms?, entrada?",
    ),
    ("quick_play", "Botão Quick Play.", "entrada?"),
    ("botao_transicao", "Botões de transição 1 a 4.", "numero"),
    ("fade_to_black", "Liga/desliga o FTB.", ""),
    ("tbar", "Posição da T-bar (0 a 1).", "valor"),
    ("preview", "Põe a entrada no Preview.", "entrada"),
    ("preview_proxima", "Próxima entrada no Preview.", ""),
    ("preview_anterior", "Entrada anterior no Preview.", ""),
    (
        "overlay_entra",
        "Entrada no ar na camada de overlay.",
        "camada (1–4), entrada",
    ),
    ("overlay_sai", "Tira a camada de overlay do ar.", "camada"),
    (
        "overlay_alterna",
        "Entra ou sai (como o botão 1–4 da entrada).",
        "camada, entrada",
    ),
    (
        "overlay_preview",
        "Camada só no Preview (entra na próxima transição).",
        "camada, entrada",
    ),
    ("overlays_saem", "Tira todas as camadas do ar.", ""),
    ("tocar", "Toca o vídeo.", "entrada?"),
    ("pausar", "Pausa o vídeo.", "entrada?"),
    ("tocar_pausar", "Toca ou pausa.", "entrada?"),
    ("reiniciar", "Volta ao começo (Mark In).", "entrada?"),
    ("posicao", "Vai para o ponto (ms).", "entrada?, ms"),
    (
        "loop",
        "Liga/desliga o loop (sem `ligado`, alterna).",
        "entrada?, ligado?",
    ),
    (
        "volume",
        "Volume da entrada em % (0–200; \"+10\"/\"-10\" ajusta).",
        "entrada?, valor",
    ),
    (
        "mudo",
        "Muda/volta o som da entrada (sem `ligado`, alterna).",
        "entrada?, ligado?",
    ),
    ("master_volume", "Volume do master em % (0–200).", "valor"),
    (
        "master_mudo",
        "Master mudo (sem `ligado`, alterna).",
        "ligado?",
    ),
    (
        "gravar",
        "Liga/desliga a gravação (sem `ligado`, alterna).",
        "ligado?",
    ),
    (
        "transmitir",
        "Liga/desliga a transmissão (todos os destinos ou um).",
        "ligado?, destino? (1–5 ou nome)",
    ),
    ("multicorder", "Liga/desliga o MultiCorder.", "ligado?"),
    (
        "externa",
        "Liga/desliga a saída Externa (NDI/SDI) ou só uma saída dela pelo nome.",
        "ligado?, saida? (nome da saída NDI/SDI)",
    ),
    (
        "playlist_iniciar",
        "Inicia a PlayList (a escolhida ou pelo nome).",
        "nome?",
    ),
    ("playlist_parar", "Para a PlayList.", ""),
    ("playlist_proximo", "Próximo item da PlayList.", ""),
    ("playlist_anterior", "Item anterior da PlayList.", ""),
    ("playlist_escolher", "Escolhe a PlayList pelo nome.", "nome"),
    (
        "texto",
        "Muda o texto de um campo do título.",
        "entrada?, campo, valor",
    ),
    (
        "navegar",
        "Abre o endereço na entrada Navegador.",
        "entrada?, url",
    ),
    (
        "navegador_voltar",
        "Volta uma página na entrada Navegador.",
        "entrada?",
    ),
    (
        "navegador_avancar",
        "Avança uma página na entrada Navegador.",
        "entrada?",
    ),
    (
        "navegador_recarregar",
        "Recarrega a página da entrada Navegador.",
        "entrada?",
    ),
];

impl Comando {
    /// Lê o JSON da API própria: `{"comando": "corte", "entrada": 2}`.
    pub fn de_json(v: &Value) -> Result<Self, String> {
        let nome = v
            .get("comando")
            .and_then(Value::as_str)
            .ok_or("falta \"comando\" (veja /api/v1/comandos)")?;
        Self::de_parametros(nome, &|chave| texto_json(v.get(chave)))
    }

    /// Monta pelo nome e pelos parâmetros (texto). Também usado pelo
    /// `GET /api/v1/comando/<nome>?entrada=…`.
    pub fn de_parametros(
        nome: &str,
        param: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        let entrada = || param("entrada").as_deref().and_then(Entrada::ler);
        let precisa_entrada =
            || entrada().ok_or_else(|| format!("\"{nome}\" precisa de \"entrada\""));
        let ligado = || param("ligado").as_deref().and_then(ler_bool);
        let camada = || -> Result<usize, String> {
            let n = param("camada")
                .and_then(|c| c.trim().parse::<usize>().ok())
                .ok_or_else(|| {
                    format!("\"{nome}\" precisa de \"camada\" (1 a {OVERLAY_CHANNELS})")
                })?;
            camada_valida(n)
        };
        let valor = || param("valor").ok_or_else(|| format!("\"{nome}\" precisa de \"valor\""));
        let ajuste = || -> Result<Ajuste, String> {
            let v = valor()?;
            Ajuste::ler(&v).ok_or_else(|| format!("valor inválido: \"{v}\""))
        };
        Ok(match nome.trim().to_lowercase().as_str() {
            "corte" => Self::Corte { entrada: entrada() },
            "transicao" => Self::Transicao {
                efeito: param("efeito")
                    .as_deref()
                    .map_or(Ok(TransitionKind::Fade), efeito)?,
                duracao_ms: param("duracao_ms").and_then(|d| d.trim().parse().ok()),
                entrada: entrada(),
            },
            "quick_play" => Self::QuickPlay { entrada: entrada() },
            "botao_transicao" => Self::BotaoTransicao(
                param("numero")
                    .and_then(|n| n.trim().parse().ok())
                    .filter(|n| (1..=4).contains(n))
                    .ok_or("\"botao_transicao\" precisa de \"numero\" de 1 a 4")?,
            ),
            "fade_to_black" | "ftb" => Self::FadeToBlack,
            "tbar" => Self::TBar(
                valor()?
                    .trim()
                    .replace(',', ".")
                    .parse::<f32>()
                    .map_err(|_| "\"valor\" da T-bar vai de 0 a 1".to_owned())?
                    .clamp(0.0, 1.0),
            ),
            "preview" => Self::Preview(precisa_entrada()?),
            "preview_proxima" => Self::PreviewProxima,
            "preview_anterior" => Self::PreviewAnterior,
            "overlay_entra" => Self::OverlayEntra {
                camada: camada()?,
                entrada: precisa_entrada()?,
            },
            "overlay_sai" => Self::OverlaySai { camada: camada()? },
            "overlay_alterna" => Self::OverlayAlterna {
                camada: camada()?,
                entrada: precisa_entrada()?,
            },
            "overlay_preview" => Self::OverlayPreview {
                camada: camada()?,
                entrada: precisa_entrada()?,
            },
            "overlays_saem" => Self::OverlaysSaem,
            "tocar" => Self::Tocar(entrada()),
            "pausar" => Self::Pausar(entrada()),
            "tocar_pausar" => Self::TocarPausar(entrada()),
            "reiniciar" => Self::Reiniciar(entrada()),
            "posicao" => Self::Posicao {
                entrada: entrada(),
                ms: param("ms")
                    .and_then(|m| m.trim().parse().ok())
                    .ok_or("\"posicao\" precisa de \"ms\"")?,
            },
            "loop" => Self::Loop {
                entrada: entrada(),
                ligado: ligado(),
            },
            "volume" => Self::Volume {
                entrada: entrada(),
                ajuste: ajuste()?,
            },
            "mudo" => Self::Mudo {
                entrada: entrada(),
                ligado: ligado(),
            },
            "master_volume" => Self::MasterVolume(ajuste()?),
            "master_mudo" => Self::MasterMudo(ligado()),
            "gravar" => Self::Gravar(ligado()),
            "transmitir" => Self::Transmitir {
                ligado: ligado(),
                destino: param("destino").as_deref().and_then(destino_1),
            },
            "multicorder" => Self::MultiCorder(ligado()),
            "externa" => Self::Externa {
                ligado: ligado(),
                saida: param("saida").filter(|n| !n.trim().is_empty()),
            },
            "playlist_iniciar" => Self::PlaylistIniciar(param("nome").filter(|n| !n.is_empty())),
            "playlist_parar" => Self::PlaylistParar,
            "playlist_proximo" => Self::PlaylistProximo,
            "playlist_anterior" => Self::PlaylistAnterior,
            "playlist_escolher" => Self::PlaylistEscolher(
                param("nome")
                    .filter(|n| !n.is_empty())
                    .ok_or("\"playlist_escolher\" precisa de \"nome\"")?,
            ),
            "texto" => Self::Texto {
                entrada: entrada(),
                campo: param("campo").ok_or("\"texto\" precisa de \"campo\"")?,
                valor: param("valor").unwrap_or_default(),
            },
            "navegar" => Self::Navegador {
                entrada: entrada(),
                acao: AcaoNavegador::Abrir(Endereco(
                    param("url")
                        .or_else(|| param("valor"))
                        .filter(|u| !u.trim().is_empty())
                        .ok_or("\"navegar\" precisa de \"url\"")?,
                )),
            },
            "navegador_voltar" => Self::Navegador {
                entrada: entrada(),
                acao: AcaoNavegador::Voltar,
            },
            "navegador_avancar" => Self::Navegador {
                entrada: entrada(),
                acao: AcaoNavegador::Avancar,
            },
            "navegador_recarregar" => Self::Navegador {
                entrada: entrada(),
                acao: AcaoNavegador::Recarregar,
            },
            outro => {
                return Err(format!(
                    "comando desconhecido: \"{outro}\" (veja /api/v1/comandos)"
                ));
            }
        })
    }

    /// Executa na engine. Nada aqui espera pipeline nem rede por muito tempo.
    pub fn executar(&self, engine: &Engine) -> Result<(), String> {
        let id = |e: &Option<Entrada>| -> Result<InputId, String> {
            match e {
                Some(e) => e.achar(engine),
                None => engine
                    .mixer_status()
                    .preview
                    .ok_or_else(|| "sem entrada (e nada no Preview)".to_owned()),
            }
        };
        let info = |input: InputId| engine.inputs().into_iter().find(|i| i.id == input);
        let liga = |pedido: Option<bool>, agora: bool| pedido.unwrap_or(!agora);
        let erro = |e: sintonia_engine::EngineError| e.to_string();
        match self {
            Self::Corte { entrada: None } => engine.cut(),
            Self::Corte { entrada: Some(e) } => engine.cut_input(e.achar(engine)?),
            Self::Transicao {
                efeito,
                duracao_ms,
                entrada,
            } => {
                if let Some(e) = entrada {
                    engine.set_preview(Some(e.achar(engine)?));
                }
                let padrao = engine.settings().quick_play.duration_ms;
                engine.transition(TransitionConfig::new(*efeito, duracao_ms.unwrap_or(padrao)));
            }
            Self::QuickPlay { entrada: None } => engine.quick_play(),
            Self::QuickPlay { entrada: Some(e) } => engine.quick_play_input(e.achar(engine)?),
            Self::BotaoTransicao(n) => engine.transition_slot(n - 1),
            Self::FadeToBlack => engine.toggle_fade_to_black(),
            Self::TBar(v) => engine.set_tbar(*v),
            Self::Preview(e) => engine.set_preview(Some(e.achar(engine)?)),
            Self::PreviewProxima | Self::PreviewAnterior => {
                let inputs = engine.inputs();
                if inputs.is_empty() {
                    return Err("não há entradas".into());
                }
                let atual = engine
                    .mixer_status()
                    .preview
                    .and_then(|p| inputs.iter().position(|i| i.id == p));
                let n = inputs.len();
                let i = match (self, atual) {
                    (Self::PreviewProxima, Some(i)) => (i + 1) % n,
                    (_, Some(i)) => (i + n - 1) % n,
                    (Self::PreviewProxima, None) => 0,
                    (_, None) => n - 1,
                };
                engine.set_preview(Some(inputs[i].id));
            }
            // Camada travada: a engine recusa (só a automação mexe nela).
            Self::OverlayEntra { camada, entrada } => engine
                .overlay_in(camada - 1, entrada.achar(engine)?)
                .map_err(erro)?,
            Self::OverlaySai { camada } => engine.overlay_out(camada - 1).map_err(erro)?,
            Self::OverlayAlterna { camada, entrada } => engine
                .overlay_toggle_input(camada - 1, entrada.achar(engine)?)
                .map_err(erro)?,
            Self::OverlayPreview { camada, entrada } => engine
                .overlay_preview_toggle(camada - 1, entrada.achar(engine)?)
                .map_err(erro)?,
            Self::OverlaysSaem => engine.overlay_out_all(),
            Self::Tocar(e) => engine.play(id(e)?).map_err(erro)?,
            Self::Pausar(e) => engine.pause(id(e)?).map_err(erro)?,
            Self::TocarPausar(e) => engine.toggle_play(id(e)?).map_err(erro)?,
            Self::Reiniciar(e) => engine.restart(id(e)?).map_err(erro)?,
            Self::Posicao { entrada, ms } => engine
                .seek(id(entrada)?, Duration::from_millis(*ms))
                .map_err(erro)?,
            Self::Loop { entrada, ligado } => {
                let input = id(entrada)?;
                let agora = info(input).is_some_and(|i| i.looping);
                engine
                    .set_looping(input, liga(*ligado, agora))
                    .map_err(erro)?;
            }
            Self::Volume { entrada, ajuste } => {
                let input = id(entrada)?;
                let agora = info(input).map_or(1.0, |i| i.volume);
                engine
                    .set_volume(input, ajuste.aplicar(agora))
                    .map_err(erro)?;
            }
            Self::Mudo { entrada, ligado } => {
                let input = id(entrada)?;
                let agora = info(input).is_some_and(|i| i.muted);
                engine
                    .set_muted(input, liga(*ligado, agora))
                    .map_err(erro)?;
            }
            Self::MasterVolume(ajuste) => {
                let agora = engine.mixer_status().master_volume;
                engine.set_master_volume(ajuste.aplicar(agora));
            }
            Self::MasterMudo(ligado) => {
                let agora = engine.mixer_status().master_muted;
                engine.set_master_muted(liga(*ligado, agora));
            }
            Self::Gravar(ligado) => {
                if liga(*ligado, engine.is_recording()) {
                    if !engine.is_recording() {
                        engine.start_recording().map_err(erro)?;
                    }
                } else {
                    engine.stop_recording();
                }
            }
            Self::Transmitir { ligado, destino } => transmitir(engine, *ligado, destino.as_ref())?,
            Self::MultiCorder(ligado) => {
                if liga(*ligado, engine.is_multicorder()) {
                    if !engine.is_multicorder() {
                        engine.start_multicorder().map_err(erro)?;
                    }
                } else {
                    engine.stop_multicorder();
                }
            }
            Self::Externa {
                ligado,
                saida: Some(nome),
            } => {
                if liga(*ligado, engine.is_external_output(nome)) {
                    engine.start_external_output(nome).map_err(erro)?;
                } else {
                    engine.stop_external_output(nome).map_err(erro)?;
                }
            }
            Self::Externa {
                ligado,
                saida: None,
            } => {
                if liga(*ligado, engine.is_external()) {
                    if !engine.is_external() {
                        engine.start_external().map_err(erro)?;
                    }
                } else {
                    engine.stop_external();
                }
            }
            Self::PlaylistIniciar(None) => {
                if engine.playlist().current.is_none() {
                    engine.playlist_start(0);
                }
            }
            Self::PlaylistIniciar(Some(nome)) => engine.playlist_start_named(nome).map_err(erro)?,
            Self::PlaylistParar => engine.playlist_stop(),
            Self::PlaylistProximo => engine.playlist_next(),
            Self::PlaylistAnterior => engine.playlist_prev(),
            Self::PlaylistEscolher(nome) => engine.playlist_select_named(nome).map_err(erro)?,
            Self::Texto {
                entrada,
                campo,
                valor,
            } => {
                let input = id(entrada)?;
                let fields = engine
                    .title_fields(input)
                    .ok_or("a entrada não é um título")?;
                let wanted = campo.trim().to_lowercase();
                let field = fields
                    .fields
                    .iter()
                    .find(|f| f.to_lowercase() == wanted)
                    .ok_or_else(|| {
                        format!(
                            "o título não tem o campo \"{campo}\" (tem: {})",
                            fields.fields.join(", ")
                        )
                    })?
                    .clone();
                let mut typed: BTreeMap<String, String> = fields.typed;
                typed.insert(field, valor.clone());
                engine.set_title_text(input, typed).map_err(erro)?;
            }
            Self::Navegador { entrada, acao } => {
                use sintonia_core::navegador::{Comando as Pagina, completar_url};
                let input = id(entrada)?;
                if info(input).is_none_or(|i| i.kind != sintonia_core::state::InputKind::Browser) {
                    return Err("a entrada não é um Navegador".into());
                }
                let pedido = match acao {
                    AcaoNavegador::Abrir(Endereco(url)) => Pagina::Navegar {
                        url: completar_url(url),
                    },
                    AcaoNavegador::Voltar => Pagina::Voltar,
                    AcaoNavegador::Avancar => Pagina::Avancar,
                    AcaoNavegador::Recarregar => Pagina::Recarregar,
                };
                engine.browser_command(input, pedido).map_err(erro)?;
            }
        }
        Ok(())
    }
}

fn transmitir(
    engine: &Engine,
    ligado: Option<bool>,
    destino: Option<&Destino>,
) -> Result<(), String> {
    let erro = |e: sintonia_engine::EngineError| e.to_string();
    let Some(destino) = destino else {
        return match ligado {
            Some(true) if !engine.is_streaming() => engine.start_streaming().map_err(erro),
            Some(true) => Ok(()),
            Some(false) => {
                engine.stop_streaming();
                Ok(())
            }
            None => engine.toggle_streaming().map_err(erro),
        };
    };
    let i = match destino {
        Destino::Indice(i) => *i,
        Destino::Nome(nome) => engine
            .stream_destination_by_name(nome)
            .ok_or_else(|| format!("não há destino \"{nome}\""))?,
    };
    let infos = engine.stream_infos();
    let info = infos
        .get(i)
        .ok_or_else(|| format!("não há destino {}", i + 1))?;
    let ativo = info.state.is_active();
    match ligado {
        Some(true) if !ativo => engine.start_stream_destination(i).map_err(erro),
        Some(true) => Ok(()),
        Some(false) => {
            engine.stop_stream_destination(i);
            Ok(())
        }
        None => engine.toggle_stream_destination(i).map_err(erro),
    }
}

/// Número de camada (1 a 4) válido.
pub(crate) fn camada_valida(n: usize) -> Result<usize, String> {
    if (1..=OVERLAY_CHANNELS).contains(&n) {
        Ok(n)
    } else {
        Err(format!(
            "o Sintonia tem {OVERLAY_CHANNELS} camadas de overlay (pedida a {n})"
        ))
    }
}

/// Efeito pelo nome ("fade", "wipe"…; também os nomes da tela).
pub(crate) fn efeito(nome: &str) -> Result<TransitionKind, String> {
    let n = nome.trim().to_lowercase();
    TransitionKind::ALL
        .into_iter()
        .find(|k| k.label().to_lowercase() == n || format!("{k:?}").to_lowercase() == n)
        .or(match n.as_str() {
            "corte" => Some(TransitionKind::Cut),
            _ => None,
        })
        .ok_or_else(|| format!("efeito desconhecido: \"{nome}\" (corte, fade, wipe, slide, zoom)"))
}

/// Destino na API própria: 1–5 ou nome.
fn destino_1(texto: &str) -> Option<Destino> {
    let t = texto.trim();
    if t.is_empty() {
        return None;
    }
    Some(match t.parse::<usize>() {
        Ok(n) if n >= 1 => Destino::Indice(n - 1),
        _ => Destino::Nome(t.to_owned()),
    })
}

/// "1", "sim", "true", "ligado"… → `true`; "0", "não", "false"… → `false`.
pub(crate) fn ler_bool(texto: &str) -> Option<bool> {
    match texto.trim().to_lowercase().as_str() {
        "1" | "true" | "sim" | "ligado" | "ligar" | "on" => Some(true),
        "0" | "false" | "nao" | "não" | "desligado" | "desligar" | "off" => Some(false),
        _ => None,
    }
}

/// Valor JSON como texto ("2" e 2 valem o mesmo).
fn texto_json(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_input_by_number_key_or_name() {
        assert_eq!(Entrada::ler("2"), Some(Entrada::Numero(2)));
        assert_eq!(
            Entrada::ler("input-17"),
            Some(Entrada::Chave(InputId::from_raw(17)))
        );
        assert_eq!(
            Entrada::ler(" Câmera 1 "),
            Some(Entrada::Nome("Câmera 1".into()))
        );
        assert_eq!(Entrada::ler("  "), None);
    }

    #[test]
    fn volume_takes_absolute_and_relative_values() {
        assert_eq!(Ajuste::ler("80"), Some(Ajuste::Valor(80.0)));
        assert_eq!(Ajuste::ler("+10"), Some(Ajuste::Mais(10.0)));
        assert_eq!(Ajuste::ler("-=5"), Some(Ajuste::Mais(-5.0)));
        assert!((Ajuste::Mais(10.0).aplicar(0.5) - 0.6).abs() < 1e-6);
        assert!((Ajuste::Valor(500.0).aplicar(1.0) - 2.0).abs() < 1e-6);
    }

    #[test]
    fn json_commands_are_parsed_with_their_parameters() {
        let c =
            Comando::de_json(&json!({"comando": "overlay_entra", "camada": 2, "entrada": "Logo"}));
        assert_eq!(
            c,
            Ok(Comando::OverlayEntra {
                camada: 2,
                entrada: Entrada::Nome("Logo".into())
            })
        );
        let c =
            Comando::de_json(&json!({"comando": "transicao", "efeito": "wipe", "duracao_ms": 300}));
        assert_eq!(
            c,
            Ok(Comando::Transicao {
                efeito: TransitionKind::Wipe,
                duracao_ms: Some(300),
                entrada: None
            })
        );
        assert_eq!(
            Comando::de_json(&json!({"comando": "transmitir", "ligado": true, "destino": 2})),
            Ok(Comando::Transmitir {
                ligado: Some(true),
                destino: Some(Destino::Indice(1))
            })
        );
        assert_eq!(
            Comando::de_json(&json!({"comando": "externa", "ligado": true, "saida": "NDI 2"})),
            Ok(Comando::Externa {
                ligado: Some(true),
                saida: Some("NDI 2".into())
            })
        );
        assert_eq!(
            Comando::de_json(&json!({"comando": "externa"})),
            Ok(Comando::Externa {
                ligado: None,
                saida: None
            })
        );
        assert!(Comando::de_json(&json!({"comando": "overlay_sai", "camada": 7})).is_err());
        assert!(Comando::de_json(&json!({"comando": "voar"})).is_err());
        assert!(Comando::de_json(&json!({"entrada": 1})).is_err());
    }

    #[test]
    fn every_listed_command_is_known() {
        for (nome, _, _) in COMANDOS {
            let r = Comando::de_parametros(nome, &|_| None);
            if let Err(e) = r {
                assert!(!e.starts_with("comando desconhecido"), "{nome}: {e}");
            }
        }
    }
}
