//! XML de estado no formato do vMix (`/api` sem Function e `XML` no TCP), o
//! tally (`TALLY`) e consultas simples ao XML (`XMLTEXT`).

use sintonia_core::state::{InputKind, PlaybackState};
use sintonia_core::transition::TransitionKind;

use crate::estado::{Estado, Tally, VERSAO};

/// Um elemento do XML.
#[derive(Debug, Default)]
struct No {
    nome: &'static str,
    atributos: Vec<(&'static str, String)>,
    texto: String,
    filhos: Vec<No>,
}

impl No {
    fn novo(nome: &'static str) -> Self {
        Self {
            nome,
            ..Self::default()
        }
    }

    fn texto(nome: &'static str, texto: impl Into<String>) -> Self {
        Self {
            nome,
            texto: texto.into(),
            ..Self::default()
        }
    }

    fn attr(mut self, nome: &'static str, valor: impl ToString) -> Self {
        self.atributos.push((nome, valor.to_string()));
        self
    }

    fn escrever(&self, saida: &mut String) {
        saida.push('<');
        saida.push_str(self.nome);
        for (k, v) in &self.atributos {
            saida.push(' ');
            saida.push_str(k);
            saida.push_str("=\"");
            escapar(v, saida);
            saida.push('"');
        }
        if self.texto.is_empty() && self.filhos.is_empty() {
            saida.push_str(" />");
            return;
        }
        saida.push('>');
        escapar(&self.texto, saida);
        for f in &self.filhos {
            f.escrever(saida);
        }
        saida.push_str("</");
        saida.push_str(self.nome);
        saida.push('>');
    }

    /// Caminho simples no estilo XPath: `inputs/input[2]/@title`,
    /// `inputs/input[@title='Logo']`, `overlays/overlay[1]`. Devolve o texto
    /// do elemento ou o valor do atributo.
    fn consultar(&self, caminho: &str) -> Option<String> {
        let mut atual = self;
        let partes: Vec<&str> = caminho.split('/').filter(|p| !p.is_empty()).collect();
        for (i, parte) in partes.iter().enumerate() {
            if let Some(attr) = parte.strip_prefix('@') {
                if i + 1 != partes.len() {
                    return None;
                }
                return atual
                    .atributos
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(attr))
                    .map(|(_, v)| v.clone());
            }
            let (nome, filtro) = match parte.split_once('[') {
                Some((n, resto)) => (n, Some(resto.strip_suffix(']')?)),
                None => (*parte, None),
            };
            let mut candidatos = atual
                .filhos
                .iter()
                .filter(|f| f.nome.eq_ignore_ascii_case(nome));
            atual = match filtro {
                None => candidatos.next()?,
                Some(f) if f.starts_with('@') => {
                    let (attr, valor) = f[1..].split_once('=')?;
                    let valor = valor.trim().trim_matches(|c| c == '\'' || c == '"');
                    candidatos.find(|c| {
                        c.atributos
                            .iter()
                            .any(|(k, v)| k.eq_ignore_ascii_case(attr.trim()) && v == valor)
                    })?
                }
                Some(f) => candidatos.nth(f.trim().parse::<usize>().ok()?.checked_sub(1)?)?,
            };
        }
        Some(atual.texto.clone())
    }
}

fn escapar(texto: &str, saida: &mut String) {
    for c in texto.chars() {
        match c {
            '&' => saida.push_str("&amp;"),
            '<' => saida.push_str("&lt;"),
            '>' => saida.push_str("&gt;"),
            '"' => saida.push_str("&quot;"),
            '\'' => saida.push_str("&apos;"),
            c => saida.push(c),
        }
    }
}

fn sim_nao(v: bool) -> &'static str {
    if v { "True" } else { "False" }
}

/// Tipo da entrada como o vMix escreve.
fn tipo(kind: InputKind) -> &'static str {
    match kind {
        InputKind::Video => "Video",
        InputKind::Image => "Image",
        InputKind::Audio => "AudioFile",
        InputKind::Camera | InputKind::Blackmagic => "Capture",
        InputKind::Ndi => "NDI",
        InputKind::AudioDevice => "Audio",
        InputKind::Generator => "Colour",
        InputKind::Stream => "Stream",
        InputKind::Title => "GT",
        InputKind::Screen => "Desktop",
        InputKind::Browser => "Browser",
    }
}

fn reproducao(state: &PlaybackState) -> &'static str {
    match state {
        PlaybackState::Playing => "Running",
        PlaybackState::Ended => "Completed",
        PlaybackState::Loading | PlaybackState::Paused | PlaybackState::Error(_) => "Paused",
    }
}

fn efeito(kind: TransitionKind) -> &'static str {
    match kind {
        TransitionKind::Cut => "Cut",
        TransitionKind::Fade => "Fade",
        TransitionKind::Wipe => "Wipe",
        TransitionKind::Slide => "Slide",
        TransitionKind::Zoom => "Zoom",
    }
}

fn nivel(v: f32) -> String {
    format!("{:.4}", v.clamp(0.0, 1.0))
}

fn arvore(estado: &Estado) -> No {
    let mut entradas = No::novo("inputs");
    for e in &estado.entradas {
        let mut no = No::texto("input", e.titulo.clone())
            .attr("key", super::chave(e.id))
            .attr("number", e.numero)
            .attr("type", tipo(e.tipo))
            .attr("title", &e.titulo)
            .attr("shortTitle", &e.titulo)
            .attr("state", reproducao(&e.reproducao))
            .attr("position", e.posicao_ms)
            .attr("duration", e.duracao_ms)
            .attr("loop", sim_nao(e.repetir));
        if e.tem_audio {
            no = no
                .attr("muted", sim_nao(e.mudo))
                .attr("volume", format!("{:.0}", e.volume_pct))
                .attr("balance", 0)
                .attr("solo", "False")
                .attr("audiobusses", "M")
                .attr("meterF1", nivel(e.niveis[0]))
                .attr("meterF2", nivel(e.niveis[1]))
                .attr("gainDb", format!("{:.1}", e.ganho_db));
        }
        for (i, (campo, valor)) in e.textos.iter().enumerate() {
            no.filhos.push(
                No::texto("text", valor.clone())
                    .attr("index", i)
                    .attr("name", format!("{campo}.Text")),
            );
        }
        entradas.filhos.push(no);
    }
    let mut overlays = No::novo("overlays");
    for (i, (no_ar, _)) in estado.overlays.iter().enumerate() {
        let texto = no_ar.map(|n| n.to_string()).unwrap_or_default();
        overlays
            .filhos
            .push(No::texto("overlay", texto).attr("number", i + 1));
    }
    let mut transicoes = No::novo("transitions");
    for (i, (kind, ms)) in estado.transicoes.iter().enumerate() {
        transicoes.filhos.push(
            No::novo("transition")
                .attr("number", i + 1)
                .attr("effect", efeito(*kind))
                .attr("duration", ms),
        );
    }
    let mut audio = No::novo("audio");
    audio.filhos.push(
        No::novo("master")
            .attr("volume", format!("{:.0}", estado.master_volume_pct))
            .attr("muted", sim_nao(estado.master_mudo))
            .attr("meterF1", nivel(estado.master_niveis[0]))
            .attr("meterF2", nivel(estado.master_niveis[1]))
            .attr("headphonesVolume", 100),
    );
    let numero = |n: Option<usize>| n.map_or_else(|| "0".to_owned(), |n| n.to_string());
    let mut raiz = No::novo("vmix");
    raiz.filhos = vec![
        No::texto("version", super::VERSAO_VMIX),
        No::texto("edition", format!("Sintonia Stream {VERSAO}")),
        No::texto("preset", ""),
        entradas,
        overlays,
        No::texto("preview", numero(estado.preview)),
        No::texto("active", numero(estado.output)),
        No::texto("fadeToBlack", sim_nao(estado.fade_to_black)),
        transicoes,
        No::texto("recording", sim_nao(estado.gravando)),
        No::texto("external", sim_nao(estado.externa)),
        No::texto("streaming", sim_nao(estado.transmitindo)),
        No::texto("playList", sim_nao(estado.playlist_tocando)),
        No::texto("multiCorder", sim_nao(estado.multicorder)),
        No::texto("fullscreen", "False"),
        audio,
    ];
    raiz
}

/// O XML de estado do vMix.
pub fn xml(estado: &Estado) -> String {
    let mut saida = String::with_capacity(512 + estado.entradas.len() * 320);
    arvore(estado).escrever(&mut saida);
    saida
}

/// `XMLTEXT vmix/inputs/input[1]/@title` → o valor (sem o `vmix/` também).
pub fn xmltext(estado: &Estado, caminho: &str) -> Option<String> {
    let c = caminho.trim().trim_start_matches('/');
    let c = c.strip_prefix("vmix/").unwrap_or(c);
    arvore(estado).consultar(c)
}

/// Tally do vMix: um dígito por entrada (0 fora, 1 no ar, 2 no Preview).
pub fn tally(estado: &Estado) -> String {
    estado
        .entradas
        .iter()
        .map(|e| match e.tally {
            Tally::NoAr => '1',
            Tally::Preview => '2',
            Tally::Fora => '0',
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::estado::EntradaEstado;
    use std::collections::BTreeMap;

    pub(crate) fn entrada(numero: usize, titulo: &str, tally: Tally) -> EntradaEstado {
        EntradaEstado {
            numero,
            id: sintonia_core::InputId::from_raw(numero as u64 + 10),
            titulo: titulo.into(),
            tipo: InputKind::Video,
            reproducao: PlaybackState::Playing,
            posicao_ms: 1500,
            duracao_ms: 60_000,
            repetir: false,
            tem_audio: true,
            tem_video: true,
            mudo: false,
            volume_pct: 100.0,
            ganho_db: 0.0,
            niveis: [0.5, 0.25],
            tally,
            categoria: None,
            textos: BTreeMap::new(),
        }
    }

    pub(crate) fn exemplo() -> Estado {
        let mut titulo = entrada(3, "Terço <inferior>", Tally::NoAr);
        titulo.tipo = InputKind::Title;
        titulo.tem_audio = false;
        titulo.textos.insert("nome".into(), "Ana & Bia".into());
        Estado {
            preview: Some(2),
            output: Some(1),
            em_transicao: false,
            fade_to_black: false,
            entradas: vec![
                entrada(1, "Câmera", Tally::NoAr),
                entrada(2, "VT", Tally::Preview),
                titulo,
            ],
            overlays: [(Some(3), None), (None, None), (None, None), (None, None)],
            travadas: [false; 4],
            transicoes: [
                (TransitionKind::Fade, 500),
                (TransitionKind::Wipe, 1000),
                (TransitionKind::Slide, 1000),
                (TransitionKind::Cut, 0),
            ],
            gravando: true,
            transmitindo: false,
            destinos: Vec::new(),
            multicorder: false,
            externa: false,
            playlist_tocando: false,
            playlist_nome: String::new(),
            playlist_item: None,
            master_volume_pct: 100.0,
            master_mudo: false,
            master_niveis: [0.1, 0.1],
            lufs: None,
        }
    }

    #[test]
    fn the_xml_follows_the_vmix_layout_and_escapes_text() {
        let x = xml(&exemplo());
        assert!(x.starts_with("<vmix><version>27.0.0.0</version>"), "{x}");
        assert!(x.contains("<preview>2</preview><active>1</active>"), "{x}");
        assert!(x.contains("title=\"Terço &lt;inferior&gt;\""), "{x}");
        assert!(
            x.contains("<text index=\"0\" name=\"nome.Text\">Ana &amp; Bia</text>"),
            "{x}"
        );
        assert!(
            x.contains("<overlay number=\"1\">3</overlay><overlay number=\"2\" />"),
            "{x}"
        );
        assert!(x.contains("<recording>True</recording>"), "{x}");
        assert!(
            x.contains("key=\"00000000-0000-4000-8000-00000000000b\""),
            "{x}"
        );
    }

    #[test]
    fn tally_and_xmltext_read_the_same_state() {
        let e = exemplo();
        assert_eq!(tally(&e), "121");
        assert_eq!(xmltext(&e, "vmix/active").as_deref(), Some("1"));
        assert_eq!(
            xmltext(&e, "vmix/inputs/input[2]/@title").as_deref(),
            Some("VT")
        );
        assert_eq!(
            xmltext(&e, "vmix/inputs/input[@title='VT']/@number").as_deref(),
            Some("2")
        );
        assert_eq!(
            xmltext(&e, "vmix/inputs/input[3]/text[1]").as_deref(),
            Some("Ana & Bia")
        );
        assert_eq!(xmltext(&e, "overlays/overlay[1]").as_deref(), Some("3"));
        assert_eq!(xmltext(&e, "vmix/inputs/input[9]/@title"), None);
    }
}
