//! TCP no formato do vMix (porta 8099): o que o Companion e o Stream Deck
//! usam. Uma linha por comando (`TALLY`, `FUNCTION Cut Input=2`, `XML`,
//! `XMLTEXT …`, `SUBSCRIBE TALLY|ACTS`, `UNSUBSCRIBE …`, `ACTS …`, `VERSION`,
//! `QUIT`). O protocolo não tem senha: só ligue em rede confiável.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sintonia_core::state::PlaybackState;

use crate::estado::Estado;
use crate::http::{ler_consulta, parametro};
use crate::servidor::Contexto;

const PASSO: Duration = Duration::from_millis(100);
const LIMITE_LINHA: usize = 64 * 1024;

#[derive(Default)]
struct Sessao {
    tally: bool,
    acts: bool,
    ultimo_tally: String,
    ultimos_acts: BTreeMap<String, &'static str>,
}

/// Atende uma conexão até o cliente sair.
pub(crate) fn atender(ctx: &Arc<Contexto>, mut stream: TcpStream, geracao: u64) {
    let _ = stream.set_read_timeout(Some(PASSO));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    if escrever(
        &mut stream,
        &format!("VERSION OK {}\r\n", super::VERSAO_VMIX),
    )
    .is_err()
    {
        return;
    }
    tracing::debug!("API: cliente TCP (vMix) conectado");
    let mut sessao = Sessao::default();
    let mut buf: Vec<u8> = Vec::new();
    let mut pedaco = [0u8; 4096];
    let mut proximo = Instant::now() + PASSO;
    while ctx.ativo(geracao) {
        match stream.read(&mut pedaco) {
            Ok(0) => return,
            Ok(n) => buf.extend_from_slice(&pedaco[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
        while let Some(fim) = buf.iter().position(|&b| b == b'\n') {
            let linha: Vec<u8> = buf.drain(..=fim).collect();
            let linha = String::from_utf8_lossy(&linha).trim().to_owned();
            if linha.is_empty() {
                continue;
            }
            let (resposta, sair) = responder(ctx, &mut sessao, &linha);
            if escrever(&mut stream, &resposta).is_err() || sair {
                return;
            }
        }
        if buf.len() > LIMITE_LINHA {
            return;
        }
        if (sessao.tally || sessao.acts) && Instant::now() >= proximo {
            proximo = Instant::now() + PASSO;
            let estado = ctx.estado();
            let mut saida = String::new();
            if sessao.tally {
                let t = super::tally(&estado);
                if t != sessao.ultimo_tally {
                    saida.push_str(&format!("TALLY OK {t}\r\n"));
                    sessao.ultimo_tally = t;
                }
            }
            if sessao.acts {
                let atuais = acts(&estado);
                for (chave, valor) in &atuais {
                    if sessao.ultimos_acts.get(chave) != Some(valor) {
                        saida.push_str(&format!("ACTS OK {chave} {valor}\r\n"));
                    }
                }
                sessao.ultimos_acts = atuais;
            }
            if !saida.is_empty() && escrever(&mut stream, &saida).is_err() {
                return;
            }
        }
    }
}

fn escrever(stream: &mut TcpStream, texto: &str) -> std::io::Result<()> {
    stream.write_all(texto.as_bytes())?;
    stream.flush()
}

/// Responde uma linha; `true` = fechar a conexão depois.
fn responder(ctx: &Contexto, sessao: &mut Sessao, linha: &str) -> (String, bool) {
    let (cmd, resto) = linha.split_once(' ').unwrap_or((linha, ""));
    let cmd = cmd.to_ascii_uppercase();
    let resto = resto.trim();
    let r = match cmd.as_str() {
        "TALLY" => format!("TALLY OK {}\r\n", super::tally(&ctx.estado())),
        "FUNCTION" => {
            let (funcao, consulta) = resto.split_once(' ').unwrap_or((resto, ""));
            let consulta = ler_consulta(consulta.trim());
            tracing::debug!(funcao, "API (vMix TCP)");
            let r = super::executar(&ctx.engine, funcao, &|k| parametro(&consulta, k));
            ctx.invalidar_estado();
            match r {
                Ok(()) => "FUNCTION OK Completed\r\n".to_owned(),
                Err(e) => format!("FUNCTION ER {}\r\n", uma_linha(&e)),
            }
        }
        "XML" => {
            let xml = super::xml(&ctx.estado());
            // O tamanho conta o XML e o \r\n do fim.
            format!("XML {}\r\n{xml}\r\n", xml.len() + 2)
        }
        "XMLTEXT" => match super::xmltext(&ctx.estado(), resto) {
            Some(v) => format!("XMLTEXT OK {}\r\n", uma_linha(&v)),
            None => "XMLTEXT ER não encontrado\r\n".to_owned(),
        },
        "SUBSCRIBE" | "UNSUBSCRIBE" => {
            let ligar = cmd == "SUBSCRIBE";
            let alvo = resto.to_ascii_uppercase();
            match alvo.as_str() {
                "TALLY" => {
                    sessao.tally = ligar;
                    sessao.ultimo_tally.clear();
                    format!("{cmd} OK TALLY\r\n")
                }
                "ACTS" => {
                    sessao.acts = ligar;
                    // Só mudanças daqui em diante (o estado inicial vem do XML).
                    sessao.ultimos_acts = if ligar {
                        acts(&ctx.estado())
                    } else {
                        BTreeMap::new()
                    };
                    format!("{cmd} OK ACTS\r\n")
                }
                _ => format!("{cmd} ER use TALLY ou ACTS\r\n"),
            }
        }
        "ACTS" => consultar_acts(&ctx.estado(), resto),
        "VERSION" => format!("VERSION OK {}\r\n", super::VERSAO_VMIX),
        "QUIT" => return ("QUIT OK Bye\r\n".to_owned(), true),
        _ => format!("{cmd} ER comando desconhecido\r\n"),
    };
    (r, false)
}

fn uma_linha(texto: &str) -> String {
    texto.replace(['\r', '\n'], " ")
}

/// Ativadores do vMix (`ACTS OK Input 3 1`, `ACTS OK Recording 1`…).
fn acts(e: &Estado) -> BTreeMap<String, &'static str> {
    let b = |v: bool| if v { "1" } else { "0" };
    let mut m = BTreeMap::new();
    for ent in &e.entradas {
        let n = ent.numero;
        m.insert(format!("Input {n}"), b(e.output == Some(n)));
        m.insert(format!("InputPreview {n}"), b(e.preview == Some(n)));
        m.insert(
            format!("InputPlaying {n}"),
            b(ent.reproducao == PlaybackState::Playing),
        );
        if ent.tem_audio {
            m.insert(format!("InputAudio {n}"), b(!ent.mudo));
        }
        for (i, (no_ar, _)) in e.overlays.iter().enumerate() {
            m.insert(format!("Overlay{} {n}", i + 1), b(*no_ar == Some(n)));
        }
    }
    m.insert("FadeToBlack".into(), b(e.fade_to_black));
    m.insert("Recording".into(), b(e.gravando));
    m.insert("Streaming".into(), b(e.transmitindo));
    m.insert("External".into(), b(e.externa));
    m.insert("MultiCorder".into(), b(e.multicorder));
    m.insert("PlayList".into(), b(e.playlist_tocando));
    m.insert("MasterAudio".into(), b(!e.master_mudo));
    m.insert("FullScreen".into(), "0");
    m
}

/// `ACTS Input` → a entrada no ar; `ACTS InputAudio 3` → o valor dela.
fn consultar_acts(e: &Estado, resto: &str) -> String {
    let mut partes = resto.split_whitespace();
    let Some(nome) = partes.next() else {
        return "ACTS ER falta o nome do ativador\r\n".to_owned();
    };
    let todos = acts(e);
    let achado = todos
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(nome))
        .map(|(k, v)| format!("{k} {v}"))
        .or_else(|| {
            let chave = format!("{nome} {}", partes.next()?);
            todos
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(&chave))
                .map(|(k, v)| format!("{k} {v}"))
        })
        .or_else(|| {
            let prefixo = format!("{} ", nome.to_ascii_lowercase());
            todos
                .iter()
                .find(|(k, v)| k.to_ascii_lowercase().starts_with(&prefixo) && **v == "1")
                .map(|(k, v)| format!("{k} {v}"))
        });
    match achado {
        Some(a) => format!("ACTS OK {a}\r\n"),
        None => format!("ACTS ER {nome}\r\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vmix::xml::tests::exemplo;

    #[test]
    fn activators_follow_the_state() {
        let e = exemplo();
        let a = acts(&e);
        assert_eq!(a["Input 1"], "1");
        assert_eq!(a["InputPreview 2"], "1");
        assert_eq!(a["Overlay1 3"], "1");
        assert_eq!(a["Overlay2 3"], "0");
        assert_eq!(a["Recording"], "1");
        assert!(!a.contains_key("InputAudio 3"), "título sem áudio");
        assert_eq!(consultar_acts(&e, "Input"), "ACTS OK Input 1 1\r\n");
        assert_eq!(consultar_acts(&e, "recording"), "ACTS OK Recording 1\r\n");
        assert_eq!(
            consultar_acts(&e, "InputAudio 2"),
            "ACTS OK InputAudio 2 1\r\n"
        );
        assert_eq!(consultar_acts(&e, "Voar"), "ACTS ER Voar\r\n");
    }
}
