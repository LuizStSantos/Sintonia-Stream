//! WebSocket da API própria (`/api/v1/ws`): manda o estado assim que algo
//! muda (conferido a cada 100 ms; se só o tempo dos vídeos andou, no máximo
//! 1 vez por segundo), os medidores para quem assinar e recebe comandos com
//! resposta.
//!
//! Mensagens do cliente (JSON):
//! - `{"comando": "corte", "entrada": 2, "id": 7}` → `{"tipo": "resposta", "id": 7, "ok": true}`
//! - `{"assinar": "niveis"}` / `{"cancelar": "niveis"}`
//! - `{"pedir": "estado"}`

use std::io::{ErrorKind, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::handshake::derive_accept_key;
use tungstenite::protocol::{Role, WebSocketConfig};
use tungstenite::{Message, WebSocket};

use crate::comando::Comando;
use crate::estado::VERSAO;
use crate::servidor::Contexto;

/// De quanto em quanto tempo o estado é conferido (e os níveis enviados).
const PASSO: Duration = Duration::from_millis(100);
/// Só o tempo dos vídeos andou: manda no máximo uma vez neste intervalo.
const PASSO_DO_TEMPO: Duration = Duration::from_secs(1);

/// Termina o aperto de mão e conversa até o cliente sair.
pub(crate) fn atender(ctx: &Arc<Contexto>, mut stream: TcpStream, chave: &str, geracao: u64) {
    let resposta = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {}\r\n\r\n",
        derive_accept_key(chave.as_bytes())
    );
    if stream.write_all(resposta.as_bytes()).is_err() {
        return;
    }
    let _ = stream.set_read_timeout(Some(PASSO));
    let mut config = WebSocketConfig::default();
    config.max_message_size = Some(64 * 1024);
    config.max_frame_size = Some(64 * 1024);
    let mut ws = WebSocket::from_raw_socket(stream, Role::Server, Some(config));
    tracing::debug!("API: cliente WebSocket conectado");

    let mut sessao = Sessao::default();
    if enviar(&mut ws, &json!({"tipo": "ola", "versao": VERSAO})).is_err() {
        return;
    }
    let mut proximo = Instant::now();
    while ctx.ativo(geracao) {
        match ws.read() {
            Ok(Message::Text(t)) => {
                let resposta = sessao.mensagem(ctx, t.as_str());
                if resposta.get("tipo").is_some() && enviar(&mut ws, &resposta).is_err() {
                    return;
                }
                if sessao.mandar_estado {
                    proximo = Instant::now();
                }
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
        if Instant::now() >= proximo {
            proximo = Instant::now() + PASSO;
            let estado = ctx.estado();
            let v = estado.json(false);
            let sem_tempo = sem_posicao(&v);
            let mudou = sessao.ultimo_sem_tempo.as_ref() != Some(&sem_tempo);
            let so_tempo = !mudou
                && sessao.ultimo.as_ref() != Some(&v)
                && sessao.enviado.elapsed() >= PASSO_DO_TEMPO;
            if sessao.mandar_estado || mudou || so_tempo {
                if enviar(&mut ws, &json!({"tipo": "estado", "estado": v})).is_err() {
                    return;
                }
                sessao.ultimo = Some(v);
                sessao.ultimo_sem_tempo = Some(sem_tempo);
                sessao.enviado = Instant::now();
                sessao.mandar_estado = false;
            }
            if sessao.niveis && enviar(&mut ws, &estado.niveis_json()).is_err() {
                return;
            }
        }
    }
    // Reconfigurada ou fechando o programa.
    let _ = ws.close(None);
    let _ = ws.flush();
}

struct Sessao {
    ultimo: Option<Value>,
    /// O último estado enviado sem a posição dos vídeos.
    ultimo_sem_tempo: Option<Value>,
    enviado: Instant,
    niveis: bool,
    /// Manda o estado já (depois de um comando ou de `pedir`).
    mandar_estado: bool,
}

impl Default for Sessao {
    fn default() -> Self {
        Self {
            ultimo: None,
            ultimo_sem_tempo: None,
            enviado: Instant::now(),
            niveis: false,
            mandar_estado: false,
        }
    }
}

/// O estado sem `posicao_ms` (que anda sozinha enquanto o vídeo toca).
fn sem_posicao(v: &Value) -> Value {
    let mut v = v.clone();
    if let Some(entradas) = v.get_mut("entradas").and_then(Value::as_array_mut) {
        for e in entradas {
            if let Some(o) = e.as_object_mut() {
                o.remove("posicao_ms");
            }
        }
    }
    v
}

impl Sessao {
    /// Trata uma mensagem do cliente; devolve a resposta (ou `{}` para nenhuma).
    fn mensagem(&mut self, ctx: &Contexto, texto: &str) -> Value {
        let Ok(v) = serde_json::from_str::<Value>(texto) else {
            return json!({"tipo": "resposta", "ok": false, "erro": "JSON inválido"});
        };
        let id = v.get("id").cloned().unwrap_or(Value::Null);
        let responde = |r: Result<(), String>| match r {
            Ok(()) => json!({"tipo": "resposta", "id": id, "ok": true}),
            Err(e) => json!({"tipo": "resposta", "id": id, "ok": false, "erro": e}),
        };
        if v.get("comando").is_some() {
            let r = Comando::de_json(&v).and_then(|c| {
                tracing::debug!(comando = ?c, "API (WebSocket)");
                c.executar(&ctx.engine)
            });
            ctx.invalidar_estado();
            self.mandar_estado = true;
            return responde(r);
        }
        let alvo = |chave: &str| v.get(chave).and_then(Value::as_str);
        if let Some(a) = alvo("assinar") {
            return responde(self.assinar(a, true));
        }
        if let Some(a) = alvo("cancelar") {
            return responde(self.assinar(a, false));
        }
        if alvo("pedir") == Some("estado") {
            self.mandar_estado = true;
            return json!({});
        }
        responde(Err(
            "mensagem desconhecida: use \"comando\", \"assinar\", \"cancelar\" ou \"pedir\"".into(),
        ))
    }

    fn assinar(&mut self, o_que: &str, ligar: bool) -> Result<(), String> {
        match o_que {
            "niveis" => {
                self.niveis = ligar;
                Ok(())
            }
            outro => Err(format!("não há assinatura \"{outro}\" (só \"niveis\")")),
        }
    }
}

fn enviar(ws: &mut WebSocket<TcpStream>, v: &Value) -> Result<(), tungstenite::Error> {
    ws.send(Message::text(v.to_string()))
}
