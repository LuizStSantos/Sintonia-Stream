//! Estado do programa para a API: uma foto tirada da engine, que vira o JSON
//! da API própria (e, na camada `crate::vmix`, o XML e o tally do vMix).
//! Nunca leva a chave de transmissão nem endereços dos destinos.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use sintonia_core::InputId;
use sintonia_core::overlay::OVERLAY_CHANNELS;
use sintonia_core::state::{InputKind, OutputState, PlaybackState};
use sintonia_core::transition::TransitionKind;
use sintonia_engine::Engine;

/// Versão do Sintonia Stream (a do workspace).
pub const VERSAO: &str = env!("CARGO_PKG_VERSION");

/// Onde a entrada aparece agora.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tally {
    Fora,
    /// No Output (inclusive numa camada de overlay no ar).
    NoAr,
    Preview,
}

/// Uma entrada.
#[derive(Debug, Clone, PartialEq)]
pub struct EntradaEstado {
    pub numero: usize,
    /// Não muda quando a ordem muda (no JSON, a chave "input-7").
    pub id: InputId,
    pub titulo: String,
    pub tipo: InputKind,
    pub reproducao: PlaybackState,
    pub posicao_ms: u64,
    pub duracao_ms: u64,
    pub repetir: bool,
    pub tem_audio: bool,
    pub tem_video: bool,
    pub mudo: bool,
    /// Volume em % (100 = normal, até 200).
    pub volume_pct: f32,
    pub ganho_db: f32,
    pub niveis: [f32; 2],
    pub tally: Tally,
    pub categoria: Option<u8>,
    /// Títulos: o texto de cada campo agora.
    pub textos: BTreeMap<String, String>,
}

/// Um destino de transmissão configurado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DestinoEstado {
    pub numero: usize,
    pub nome: String,
    pub situacao: &'static str,
    pub no_ar: bool,
}

/// A foto do programa.
#[derive(Debug, Clone, PartialEq)]
pub struct Estado {
    pub preview: Option<usize>,
    pub output: Option<usize>,
    pub em_transicao: bool,
    pub fade_to_black: bool,
    pub entradas: Vec<EntradaEstado>,
    /// Camadas 1–4: entrada no Output e entrada só no Preview.
    pub overlays: [(Option<usize>, Option<usize>); OVERLAY_CHANNELS],
    /// Camadas travadas nas Configurações (os comandos de overlay recusam).
    pub travadas: [bool; OVERLAY_CHANNELS],
    /// Botões de transição 1–4.
    pub transicoes: [(TransitionKind, u32); 4],
    pub gravando: bool,
    pub transmitindo: bool,
    pub destinos: Vec<DestinoEstado>,
    pub multicorder: bool,
    pub externa: bool,
    pub playlist_tocando: bool,
    pub playlist_nome: String,
    pub playlist_item: Option<usize>,
    pub master_volume_pct: f32,
    pub master_mudo: bool,
    pub master_niveis: [f32; 2],
    pub lufs: Option<f32>,
}

impl Estado {
    /// Tira a foto (só leituras rápidas da engine).
    pub fn ler(engine: &Engine) -> Self {
        let snap = engine.snapshot();
        let settings = engine.settings();
        let numero = |id| snap.inputs.iter().find(|i| i.id == id).map(|i| i.number);
        let mixer = &snap.mixer;
        let no_ar: Vec<_> = mixer
            .program
            .into_iter()
            .chain(mixer.overlays.iter().filter_map(|o| o.input))
            .collect();
        let mut overlays = [(None, None); OVERLAY_CHANNELS];
        for (slot, layer) in overlays.iter_mut().zip(mixer.overlays.iter()) {
            *slot = (layer.input.and_then(numero), layer.preview.and_then(numero));
        }
        let travadas = mixer.overlays.map(|o| o.locked);
        let entradas = snap
            .inputs
            .iter()
            .map(|i| EntradaEstado {
                numero: i.number,
                id: i.id,
                titulo: i.title.clone(),
                tipo: i.kind,
                reproducao: i.state.clone(),
                posicao_ms: i.position.map_or(0, |d| d.as_millis() as u64),
                duracao_ms: i.duration.map_or(0, |d| d.as_millis() as u64),
                repetir: i.looping,
                tem_audio: i.has_audio,
                tem_video: i.has_video,
                mudo: i.muted,
                volume_pct: i.volume * 100.0,
                ganho_db: i.gain_db,
                niveis: i.levels,
                tally: if no_ar.contains(&i.id) {
                    Tally::NoAr
                } else if mixer.preview == Some(i.id) {
                    Tally::Preview
                } else {
                    Tally::Fora
                },
                categoria: i.category,
                textos: if i.kind == InputKind::Title {
                    engine
                        .title_fields(i.id)
                        .map(|f| {
                            f.fields
                                .iter()
                                .map(|name| {
                                    let v = f.values.get(name).cloned().unwrap_or_default();
                                    (name.clone(), v)
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    BTreeMap::new()
                },
            })
            .collect();
        let destinos = settings
            .stream
            .destinations
            .iter()
            .zip(snap.streams.iter())
            .enumerate()
            .filter(|(_, (d, _))| d.is_configured())
            .map(|(i, (d, info))| DestinoEstado {
                numero: i + 1,
                nome: d.label(i),
                situacao: situacao(&info.state),
                no_ar: matches!(info.state, OutputState::Running { .. }),
            })
            .collect();
        let pl = engine.playlist();
        let transicoes = settings.transitions.map(|t| (t.kind, t.duration_ms));
        Self {
            preview: mixer.preview.and_then(numero),
            output: mixer.program.and_then(numero),
            em_transicao: mixer.transition.is_some(),
            fade_to_black: mixer.ftb_active,
            entradas,
            overlays,
            travadas,
            transicoes,
            gravando: engine.is_recording(),
            transmitindo: engine.is_streaming(),
            destinos,
            multicorder: engine.is_multicorder(),
            externa: engine.is_external(),
            playlist_tocando: pl.playing.is_some(),
            playlist_nome: pl.lists.get(pl.selected).cloned().unwrap_or_default(),
            playlist_item: pl.current.map(|i| i + 1),
            master_volume_pct: mixer.master_volume * 100.0,
            master_mudo: mixer.master_muted,
            master_niveis: mixer.master_levels,
            lufs: mixer.loudness.short_term,
        }
    }

    /// JSON da API própria. `niveis`: inclui os medidores (mudam o tempo
    /// todo; o WebSocket manda à parte, só para quem pedir).
    pub fn json(&self, niveis: bool) -> Value {
        let entradas: Vec<Value> = self
            .entradas
            .iter()
            .map(|e| {
                let mut v = json!({
                    "numero": e.numero,
                    "chave": e.id.to_string(),
                    "titulo": e.titulo,
                    "tipo": tipo(e.tipo),
                    "estado": reproducao(&e.reproducao),
                    "posicao_ms": e.posicao_ms,
                    "duracao_ms": e.duracao_ms,
                    "loop": e.repetir,
                    "tem_audio": e.tem_audio,
                    "tem_video": e.tem_video,
                    "mudo": e.mudo,
                    "volume": arredonda(e.volume_pct),
                    "ganho_db": arredonda(e.ganho_db),
                    "no_ar": e.tally == Tally::NoAr,
                    "no_preview": e.tally == Tally::Preview,
                    "categoria": e.categoria,
                });
                if !e.textos.is_empty() {
                    v["textos"] = json!(e.textos);
                }
                if niveis {
                    v["niveis"] = json!(e.niveis);
                }
                v
            })
            .collect();
        let overlays: Vec<Value> = self
            .overlays
            .iter()
            .enumerate()
            .map(|(i, (no_ar, preview))| {
                json!({
                    "camada": i + 1,
                    "entrada": no_ar,
                    "preview": preview,
                    "travada": self.travadas[i],
                })
            })
            .collect();
        let transicoes: Vec<Value> = self
            .transicoes
            .iter()
            .enumerate()
            .map(|(i, (k, ms))| json!({"botao": i + 1, "efeito": k.label().to_lowercase(), "duracao_ms": ms}))
            .collect();
        let destinos: Vec<Value> = self
            .destinos
            .iter()
            .map(|d| json!({"numero": d.numero, "nome": d.nome, "estado": d.situacao, "no_ar": d.no_ar}))
            .collect();
        let mut master = json!({
            "volume": arredonda(self.master_volume_pct),
            "mudo": self.master_mudo,
            "lufs": self.lufs.map(arredonda),
        });
        if niveis {
            master["niveis"] = json!(self.master_niveis);
        }
        json!({
            "versao": VERSAO,
            "preview": self.preview,
            "output": self.output,
            "em_transicao": self.em_transicao,
            "fade_to_black": self.fade_to_black,
            "entradas": entradas,
            "overlays": overlays,
            "transicoes": transicoes,
            "gravando": self.gravando,
            "transmitindo": self.transmitindo,
            "destinos": destinos,
            "multicorder": self.multicorder,
            "externa": self.externa,
            "playlist": {
                "tocando": self.playlist_tocando,
                "nome": self.playlist_nome,
                "item": self.playlist_item,
            },
            "master": master,
        })
    }

    /// Só os medidores (WebSocket, para quem assinou "niveis").
    pub fn niveis_json(&self) -> Value {
        let entradas: serde_json::Map<String, Value> = self
            .entradas
            .iter()
            .filter(|e| e.tem_audio)
            .map(|e| (e.numero.to_string(), json!(e.niveis)))
            .collect();
        json!({"tipo": "niveis", "master": self.master_niveis, "entradas": entradas})
    }
}

/// Situação de uma saída, em palavras.
fn situacao(state: &OutputState) -> &'static str {
    match state {
        OutputState::Idle => "parado",
        OutputState::Starting => "conectando",
        OutputState::Running { .. } => "no_ar",
        OutputState::Stopping => "parando",
        OutputState::Error(_) => "erro",
    }
}

pub(crate) fn tipo(kind: InputKind) -> &'static str {
    match kind {
        InputKind::Video => "video",
        InputKind::Image => "imagem",
        InputKind::Audio => "audio",
        InputKind::Camera => "camera",
        InputKind::Blackmagic => "blackmagic",
        InputKind::Ndi => "ndi",
        InputKind::AudioDevice => "microfone",
        InputKind::Generator => "gerador",
        InputKind::Stream => "stream",
        InputKind::Title => "titulo",
        InputKind::Screen => "tela",
        InputKind::Browser => "navegador",
    }
}

fn reproducao(state: &PlaybackState) -> &'static str {
    match state {
        PlaybackState::Loading => "carregando",
        PlaybackState::Paused => "pausada",
        PlaybackState::Playing => "tocando",
        PlaybackState::Ended => "terminou",
        PlaybackState::Error(_) => "erro",
    }
}

/// Uma casa decimal (o JSON fica legível e não muda à toa).
fn arredonda(v: f32) -> f64 {
    (f64::from(v) * 10.0).round() / 10.0
}
