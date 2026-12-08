//! HTTP/1.1 simples (uma requisição por conexão) com as rotas da API própria,
//! a rota `/api` do vMix e a passagem para o WebSocket.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::comando::{COMANDOS, Comando};
use crate::estado::VERSAO;
use crate::servidor::Contexto;

const LIMITE_CABECALHO: usize = 16 * 1024;
const LIMITE_CORPO: usize = 64 * 1024;
const TEMPO_LIMITE: Duration = Duration::from_secs(5);

/// Uma requisição já lida.
#[derive(Debug, Default)]
pub(crate) struct Pedido {
    pub metodo: String,
    pub caminho: String,
    pub consulta: Vec<(String, String)>,
    pub cabecalhos: Vec<(String, String)>,
    pub corpo: Vec<u8>,
}

impl Pedido {
    pub(crate) fn cabecalho(&self, nome: &str) -> Option<&str> {
        self.cabecalhos
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(nome))
            .map(|(_, v)| v.as_str())
    }

    /// Parâmetro da URL, sem diferenciar maiúsculas.
    pub(crate) fn param(&self, nome: &str) -> Option<String> {
        parametro(&self.consulta, nome)
    }
}

/// Parâmetro de uma consulta já decodificada, sem diferenciar maiúsculas.
pub(crate) fn parametro(consulta: &[(String, String)], nome: &str) -> Option<String> {
    consulta
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(nome))
        .map(|(_, v)| v.clone())
}

struct Resposta {
    status: u16,
    tipo: &'static str,
    corpo: Vec<u8>,
    extra: Vec<(&'static str, String)>,
}

impl Resposta {
    fn json(status: u16, v: &Value) -> Self {
        Self {
            status,
            tipo: "application/json; charset=utf-8",
            corpo: v.to_string().into_bytes(),
            extra: Vec::new(),
        }
    }

    fn texto(status: u16, tipo: &'static str, corpo: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            tipo,
            corpo: corpo.into(),
            extra: Vec::new(),
        }
    }

    fn erro(status: u16, mensagem: &str) -> Self {
        Self::json(status, &json!({"ok": false, "erro": mensagem}))
    }
}

fn motivo(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        _ => "",
    }
}

fn escrever(stream: &mut TcpStream, r: &Resposta) {
    let mut cab = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\
         Cache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Headers: Authorization, Content-Type, X-Senha\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n",
        r.status,
        motivo(r.status),
        r.tipo,
        r.corpo.len()
    );
    for (k, v) in &r.extra {
        cab.push_str(k);
        cab.push_str(": ");
        cab.push_str(v);
        cab.push_str("\r\n");
    }
    cab.push_str("\r\n");
    let _ = stream.write_all(cab.as_bytes());
    let _ = stream.write_all(&r.corpo);
    let _ = stream.flush();
}

/// Atende uma conexão HTTP (ou passa para o WebSocket).
pub(crate) fn atender(ctx: &Arc<Contexto>, mut stream: TcpStream, geracao: u64) {
    let _ = stream.set_read_timeout(Some(TEMPO_LIMITE));
    let _ = stream.set_write_timeout(Some(TEMPO_LIMITE));
    let pedido = match ler_pedido(&mut stream) {
        Ok(p) => p,
        Err(r) => return escrever(&mut stream, &r),
    };
    if pedido.metodo == "OPTIONS" {
        return escrever(&mut stream, &Resposta::texto(204, "text/plain", Vec::new()));
    }
    if !autorizado(ctx, &pedido) {
        // Atraso curto: tentar senhas no chute fica lento.
        std::thread::sleep(Duration::from_millis(300));
        let mut r = Resposta::erro(401, "senha da API errada ou faltando");
        r.extra
            .push(("WWW-Authenticate", "Basic realm=\"Sintonia Stream\"".into()));
        return escrever(&mut stream, &r);
    }
    if pedido.caminho == "/api/v1/ws" {
        return match pedido.cabecalho("Sec-WebSocket-Key") {
            Some(chave) if eh_upgrade(&pedido) => {
                let chave = chave.trim().to_owned();
                crate::ws::atender(ctx, stream, &chave, geracao);
            }
            _ => escrever(
                &mut stream,
                &Resposta::erro(400, "use um cliente WebSocket neste endereço"),
            ),
        };
    }
    let r = rotear(ctx, &pedido);
    escrever(&mut stream, &r);
}

fn eh_upgrade(p: &Pedido) -> bool {
    p.metodo == "GET"
        && p.cabecalho("Upgrade")
            .is_some_and(|u| u.eq_ignore_ascii_case("websocket"))
}

fn ler_pedido(stream: &mut TcpStream) -> Result<Pedido, Resposta> {
    let mut buf = Vec::with_capacity(1024);
    let mut pedaco = [0u8; 4096];
    let (cabecalho_fim, mut pedido, tamanho) = loop {
        let n = match stream.read(&mut pedaco) {
            Ok(0) => return Err(Resposta::erro(400, "conexão fechada")),
            Ok(n) => n,
            Err(_) => return Err(Resposta::erro(408, "a requisição demorou demais")),
        };
        buf.extend_from_slice(&pedaco[..n]);
        let mut cabecalhos = [httparse::EMPTY_HEADER; 48];
        let mut req = httparse::Request::new(&mut cabecalhos);
        match req.parse(&buf) {
            Ok(httparse::Status::Complete(fim)) => {
                let (caminho, consulta) = req.path.unwrap_or("/").split_once('?').map_or_else(
                    || (req.path.unwrap_or("/").to_owned(), Vec::new()),
                    |(c, q)| (c.to_owned(), ler_consulta(q)),
                );
                let cabecalhos: Vec<(String, String)> = req
                    .headers
                    .iter()
                    .map(|h| {
                        (
                            h.name.to_owned(),
                            String::from_utf8_lossy(h.value).into_owned(),
                        )
                    })
                    .collect();
                let tamanho = cabecalhos
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("Content-Length"))
                    .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                break (
                    fim,
                    Pedido {
                        metodo: req.method.unwrap_or("GET").to_owned(),
                        caminho: decodificar(&caminho),
                        consulta,
                        cabecalhos,
                        corpo: Vec::new(),
                    },
                    tamanho,
                );
            }
            Ok(httparse::Status::Partial) if buf.len() < LIMITE_CABECALHO => {}
            Ok(httparse::Status::Partial) => {
                return Err(Resposta::erro(431, "cabeçalho grande demais"));
            }
            Err(_) => return Err(Resposta::erro(400, "requisição HTTP inválida")),
        }
    };
    if tamanho > LIMITE_CORPO {
        return Err(Resposta::erro(413, "corpo grande demais (máx. 64 KB)"));
    }
    let mut corpo = buf.split_off(cabecalho_fim);
    while corpo.len() < tamanho {
        match stream.read(&mut pedaco) {
            Ok(0) | Err(_) => return Err(Resposta::erro(408, "o corpo não chegou inteiro")),
            Ok(n) => corpo.extend_from_slice(&pedaco[..n]),
        }
    }
    corpo.truncate(tamanho);
    pedido.corpo = corpo;
    Ok(pedido)
}

/// `a=1&b=x%20y` → pares decodificados. O `+` fica `+` (o vMix usa `+=5`);
/// espaço vai como `%20`.
pub(crate) fn ler_consulta(q: &str) -> Vec<(String, String)> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (decodificar(k), decodificar(v))
        })
        .collect()
}

fn decodificar(s: &str) -> String {
    let b = s.as_bytes();
    let mut saida = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(h) = s.get(i + 1..i + 3)
            && let Ok(v) = u8::from_str_radix(h, 16)
        {
            saida.push(v);
            i += 3;
        } else {
            saida.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&saida).into_owned()
}

fn autorizado(ctx: &Contexto, p: &Pedido) -> bool {
    if !ctx.pede_senha() {
        return true;
    }
    let mut tentativas: Vec<String> = Vec::new();
    if let Some(s) = p.cabecalho("X-Senha") {
        tentativas.push(s.trim().to_owned());
    }
    if let Some(a) = p.cabecalho("Authorization") {
        let a = a.trim();
        if let Some(b64) = a
            .strip_prefix("Basic ")
            .or_else(|| a.strip_prefix("basic "))
        {
            // Qualquer usuário; vale a senha (depois do primeiro ":").
            if let Some(texto) = base64(b64.trim()).and_then(|b| String::from_utf8(b).ok()) {
                tentativas.push(
                    texto
                        .split_once(':')
                        .map_or(texto.clone(), |(_, s)| s.to_owned()),
                );
            }
        } else if let Some(t) = a
            .strip_prefix("Bearer ")
            .or_else(|| a.strip_prefix("bearer "))
        {
            tentativas.push(t.trim().to_owned());
        }
    }
    if let Some(s) = p.param("senha") {
        tentativas.push(s);
    }
    tentativas.iter().any(|t| ctx.senha_confere(t))
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let valor = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let limpo: Vec<u8> = s.bytes().filter(|&c| c != b'=').collect();
    let mut saida = Vec::with_capacity(limpo.len() * 3 / 4);
    for bloco in limpo.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in bloco.iter().enumerate() {
            n |= valor(c)? << (18 - 6 * i);
        }
        let bytes = n.to_be_bytes();
        let uteis = match bloco.len() {
            4 => 3,
            3 => 2,
            2 => 1,
            _ => return None,
        };
        saida.extend_from_slice(&bytes[1..=uteis]);
    }
    Some(saida)
}

fn rotear(ctx: &Contexto, p: &Pedido) -> Resposta {
    let caminho = p.caminho.trim_end_matches('/');
    match (p.metodo.as_str(), caminho) {
        ("GET", "" | "/api/v1") => Resposta::json(200, &indice()),
        ("GET", "/api/v1/estado") => {
            let niveis = p.param("niveis").is_some_and(|v| v != "0");
            Resposta::json(200, &ctx.estado().json(niveis))
        }
        ("GET", "/api/v1/comandos") => Resposta::json(200, &comandos_json()),
        ("POST", "/api/v1/comando") => {
            let v: Value = match serde_json::from_slice(&p.corpo) {
                Ok(v) => v,
                Err(_) => return Resposta::erro(400, "o corpo precisa ser JSON: {\"comando\": …}"),
            };
            resultado(ctx, Comando::de_json(&v))
        }
        ("GET" | "POST", c) if c.starts_with("/api/v1/comando/") => {
            let nome = &c["/api/v1/comando/".len()..];
            let consulta = &p.consulta;
            resultado(
                ctx,
                Comando::de_parametros(nome, &|k| parametro(consulta, k)),
            )
        }
        ("GET" | "POST", "/api") => vmix(ctx, p),
        (
            _,
            "" | "/api" | "/api/v1" | "/api/v1/estado" | "/api/v1/comandos" | "/api/v1/comando",
        ) => Resposta::erro(405, "método não aceito nesta rota"),
        _ => Resposta::erro(404, "rota não encontrada (veja /api/v1)"),
    }
}

fn resultado(ctx: &Contexto, comando: Result<Comando, String>) -> Resposta {
    let r = comando.and_then(|c| {
        tracing::debug!(comando = ?c, "API");
        let r = c.executar(&ctx.engine);
        ctx.invalidar_estado();
        r
    });
    match r {
        Ok(()) => Resposta::json(200, &json!({"ok": true})),
        Err(e) => Resposta::erro(400, &e),
    }
}

/// `/api` no formato do vMix: com `Function`, executa; sem, devolve o XML.
fn vmix(ctx: &Contexto, p: &Pedido) -> Resposta {
    let Some(funcao) = p.param("Function").filter(|f| !f.trim().is_empty()) else {
        return Resposta::texto(
            200,
            "text/xml; charset=utf-8",
            crate::vmix::xml(&ctx.estado()),
        );
    };
    let consulta = &p.consulta;
    tracing::debug!(funcao, "API (vMix)");
    let r = crate::vmix::executar(&ctx.engine, &funcao, &|k| parametro(consulta, k));
    ctx.invalidar_estado();
    match r {
        Ok(()) => Resposta::texto(200, "text/plain; charset=utf-8", crate::vmix::OK_HTTP),
        Err(e) => Resposta::texto(500, "text/plain; charset=utf-8", e),
    }
}

fn indice() -> Value {
    json!({
        "nome": "Sintonia Stream",
        "versao": VERSAO,
        "rotas": {
            "GET /api/v1/estado": "estado do programa (?niveis=1 inclui os medidores)",
            "GET /api/v1/comandos": "lista dos comandos",
            "POST /api/v1/comando": "executa {\"comando\": \"corte\", …}",
            "GET /api/v1/comando/<nome>?…": "executa pelo endereço (ex.: /api/v1/comando/preview?entrada=2)",
            "WS /api/v1/ws": "estado ao vivo e comandos pelo WebSocket",
            "GET /api?Function=…": "compatível com a API web do vMix (sem Function: XML)",
        },
    })
}

fn comandos_json() -> Value {
    let lista: Vec<Value> = COMANDOS
        .iter()
        .map(|(nome, descricao, parametros)| {
            json!({"comando": nome, "descricao": descricao, "parametros": parametros})
        })
        .collect();
    json!({"comandos": lista, "vmix": crate::vmix::FUNCOES})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_strings_and_basic_auth_are_decoded() {
        assert_eq!(
            ler_consulta("Function=SetText&Value=Ol%C3%A1%20mundo&x"),
            vec![
                ("Function".into(), "SetText".into()),
                ("Value".into(), "Olá mundo".into()),
                ("x".into(), String::new())
            ]
        );
        assert_eq!(ler_consulta("Value=+=5")[0].1, "+=5");
        assert_eq!(base64("dTpzZW5oYQ==").as_deref(), Some(&b"u:senha"[..]));
        assert_eq!(base64("YWI").as_deref(), Some(&b"ab"[..]));
        assert!(base64("a$b=").is_none());
    }
}
