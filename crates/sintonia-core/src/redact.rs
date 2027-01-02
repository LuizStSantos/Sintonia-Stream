//! Endereços de transmissão sem segredos, para a tela e o log.
//!
//! Um destino de transmissão pode levar segredos dentro do próprio endereço,
//! não só no campo da chave: usuário e senha (`rtmp://usuario:senha@servidor`),
//! a chave colada no caminho (`rtmp://servidor/live/CHAVE`) e parâmetros
//! (`srt://servidor:9000?streamid=publish:live/CHAVE:usuario:senha`). Nada
//! disso pode aparecer no log nem na tela (regra 4 do projeto).

/// O que aparece no lugar de um segredo.
pub const HIDDEN: &str = "•••";

/// Parâmetros que são só ajustes da conexão (SRT), mostrados como estão.
/// Todo o resto (`streamid`, `passphrase`, `key`, `token`…) tem o valor
/// escondido.
const SAFE_PARAMS: &[&str] = &[
    "latency",
    "rcvlatency",
    "peerlatency",
    "mode",
    "transtype",
    "pbkeylen",
    "maxbw",
    "oheadbw",
    "conntimeo",
    "tlpktdrop",
    "payloadsize",
    "mss",
];

/// Palavras do formato do `streamid` (MediaMTX, SRS, padrão `#!::`).
const STREAMID_WORDS: &[&str] = &["publish", "read", "play", "request", "live", "#!"];

/// Um endereço separado em partes (sem validar nada).
struct Parts<'a> {
    scheme: Option<&'a str>,
    userinfo: Option<&'a str>,
    host: &'a str,
    /// Segmentos do caminho (sem os vazios).
    path: Vec<&'a str>,
    /// Pares da consulta (`nome`, `valor`); sem `=`, o valor é `None`.
    query: Vec<(&'a str, Option<&'a str>)>,
}

fn split(url: &str) -> Parts<'_> {
    let url = url.trim();
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) => (Some(s), r),
        None => (None, url),
    };
    let rest = rest.split('#').next().unwrap_or_default();
    let (before_query, query) = match rest.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (rest, None),
    };
    let (authority, path) = match before_query.split_once('/') {
        Some((a, p)) => (a, p),
        None => (before_query, ""),
    };
    let (userinfo, host) = match authority.rsplit_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, authority),
    };
    Parts {
        scheme,
        userinfo,
        host,
        path: path.split('/').filter(|s| !s.is_empty()).collect(),
        query: query
            .unwrap_or_default()
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|p| match p.split_once('=') {
                Some((k, v)) => (k, Some(v)),
                None => (p, None),
            })
            .collect(),
    }
}

fn is_safe_param(name: &str) -> bool {
    SAFE_PARAMS.iter().any(|p| p.eq_ignore_ascii_case(name))
}

/// Endereço para mostrar ou registrar sem segredos: sem usuário e senha, só o
/// primeiro segmento do caminho (o aplicativo do RTMP: `live2`, `rtmp`, `app`)
/// e os valores da consulta escondidos, menos os ajustes da conexão
/// (`latency`, `mode`…). Ex.: `rtmp://u:s@servidor/live/CHAVE?x=1` →
/// `rtmp://servidor/live/•••?x=•••`.
pub fn safe_url(url: &str) -> String {
    let p = split(url);
    let mut out = String::new();
    if let Some(scheme) = p.scheme {
        out.push_str(scheme);
        out.push_str("://");
    }
    out.push_str(p.host);
    if let Some(first) = p.path.first() {
        out.push('/');
        out.push_str(first);
        if p.path.len() > 1 {
            out.push('/');
            out.push_str(HIDDEN);
        }
    }
    if !p.query.is_empty() {
        let query: Vec<String> = p
            .query
            .iter()
            .map(|(k, v)| match v {
                Some(v) if is_safe_param(k) => format!("{k}={v}"),
                Some(_) => format!("{k}={HIDDEN}"),
                None if is_safe_param(k) => (*k).to_owned(),
                None => HIDDEN.to_owned(),
            })
            .collect();
        out.push('?');
        out.push_str(&query.join("&"));
    }
    out
}

/// Partes secretas de um endereço (o endereço inteiro, usuário/senha, o
/// caminho depois do aplicativo, valores da consulta), das maiores para as
/// menores. Partes muito curtas (até 2 letras) ficam de fora: trocar "1" em
/// toda a mensagem só estragaria o texto.
fn secrets(url: &str) -> Vec<String> {
    let url = url.trim();
    let p = split(url);
    let mut out = vec![url.to_owned()];
    if let Some(u) = p.userinfo {
        out.push(u.to_owned());
        out.extend(u.split(':').map(str::to_owned));
    }
    if p.path.len() > 1 {
        out.push(p.path[1..].join("/"));
        out.extend(p.path[1..].iter().map(|s| (*s).to_owned()));
    }
    for (k, v) in &p.query {
        if let Some(v) = v
            && !is_safe_param(k)
        {
            out.push((*v).to_owned());
            // streamid do SRT: "publish:live/CHAVE:usuario:senha".
            out.extend(v.split([':', ',', '/', '=']).map(str::to_owned));
        }
    }
    // Palavras do próprio formato do `streamid` não são segredo.
    out.retain(|s| s.chars().count() > 2 && !STREAMID_WORDS.contains(&s.as_str()));
    out.sort_by_key(|s| std::cmp::Reverse(s.len()));
    out.dedup();
    out
}

/// Troca, num texto (mensagem de erro do GStreamer, log), o endereço pela
/// versão sem segredos e cada parte secreta dele por [`HIDDEN`].
pub fn hide_url_secrets(text: &str, url: &str) -> String {
    let url = url.trim();
    if url.is_empty() {
        return text.to_owned();
    }
    let mut out = text.replace(url, &safe_url(url));
    for secret in secrets(url).iter().skip(1) {
        out = out.replace(secret.as_str(), HIDDEN);
    }
    out
}

/// Endereços em uso agora (transmissões e entradas de stream), para tirar de
/// qualquer texto que vá para o log — inclusive os avisos do próprio
/// GStreamer, que não sabem o que é segredo.
static IN_USE: std::sync::Mutex<Vec<(u64, String)>> = std::sync::Mutex::new(Vec::new());
static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Enquanto existir, o endereço sai de tudo o que passar por
/// [`hide_urls_in_use`].
#[derive(Debug)]
pub struct UrlInUse(u64);

impl Drop for UrlInUse {
    fn drop(&mut self) {
        if let Ok(mut list) = IN_USE.lock() {
            list.retain(|(id, _)| *id != self.0);
        }
    }
}

/// Registra um endereço com segredos; `None` se estiver vazio.
pub fn url_in_use(url: &str) -> Option<UrlInUse> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut list = IN_USE.lock().ok()?;
    list.push((id, url.to_owned()));
    Some(UrlInUse(id))
}

/// [`hide_url_secrets`] com cada endereço registrado por [`url_in_use`].
pub fn hide_urls_in_use(text: &str) -> String {
    let Ok(list) = IN_USE.lock() else {
        return text.to_owned();
    };
    list.iter()
        .fold(text.to_owned(), |t, (_, url)| hide_url_secrets(&t, url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_server_addresses_stay_as_they_are() {
        assert_eq!(
            safe_url(" rtmp://a.rtmp.youtube.com/live2 "),
            "rtmp://a.rtmp.youtube.com/live2"
        );
        assert_eq!(
            safe_url("rtmps://live-api-s.facebook.com:443/rtmp/"),
            "rtmps://live-api-s.facebook.com:443/rtmp"
        );
        assert_eq!(
            safe_url("srt://servidor:9000?latency=200&mode=caller"),
            "srt://servidor:9000?latency=200&mode=caller"
        );
    }

    #[test]
    fn user_password_key_and_stream_id_never_show() {
        let url = "rtmp://operador:segredo123@servidor.exemplo:1935/live/chave-xyz";
        let safe = safe_url(url);
        assert_eq!(safe, "rtmp://servidor.exemplo:1935/live/•••");
        for s in ["operador", "segredo123", "chave-xyz"] {
            assert!(!safe.contains(s), "{s} apareceu em {safe}");
        }

        let url = "srt://servidor.exemplo:8890?streamid=publish:live/chave-xyz:operador:segredo123&latency=120";
        let safe = safe_url(url);
        assert_eq!(safe, "srt://servidor.exemplo:8890?streamid=•••&latency=120");

        let url = "rtmp://servidor/app?user=operador&pass=segredo123&token";
        assert_eq!(safe_url(url), "rtmp://servidor/app?user=•••&pass=•••&•••");
    }

    #[test]
    fn error_messages_lose_every_secret_piece() {
        let url = "srt://servidor.exemplo:8890?streamid=publish:live/chave-xyz:operador:segredo123";
        let text = format!(
            "Falha ao conectar em {url} (stream chave-xyz, usuário operador, senha segredo123)"
        );
        let clean = hide_url_secrets(&text, url);
        for s in ["operador", "segredo123", "chave-xyz"] {
            assert!(!clean.contains(s), "{s} apareceu em {clean}");
        }
        assert!(clean.contains("srt://servidor.exemplo:8890?streamid=•••"));

        let url = "rtmp://operador:segredo123@servidor/live/chave-xyz";
        let clean = hide_url_secrets("rtmp2sink: operador:segredo123 recusado", url);
        assert!(!clean.contains("segredo123") && !clean.contains("operador"));

        assert_eq!(hide_url_secrets("nada aqui", ""), "nada aqui");
    }

    #[test]
    fn urls_in_use_leave_the_log_until_released() {
        let url = "rtmp://servidor.exemplo/live/chave-registrada-1";
        let text = "aviso: publicando chave-registrada-1";
        assert_eq!(hide_urls_in_use(text), text);
        let guard = url_in_use(url).expect("registrado");
        assert_eq!(hide_urls_in_use(text), "aviso: publicando •••");
        drop(guard);
        assert_eq!(hide_urls_in_use(text), text);
        assert!(url_in_use("  ").is_none());
    }
}
