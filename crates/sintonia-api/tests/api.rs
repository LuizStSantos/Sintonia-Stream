//! A API de verdade: engine com entradas, servidor em portas reais e clientes
//! HTTP, WebSocket e TCP (formato do vMix).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sintonia_api::{ApiServer, ApiStatus};
use sintonia_core::VideoFormat;
use sintonia_core::capture::{AudioChoice, CaptureRequest, VideoChoice};
use sintonia_core::settings::{Settings, StreamDestination};
use sintonia_engine::Engine;

const SENHA: &str = "senha-da-api";
const CHAVE: &str = "chave-de-transmissao-secreta";

fn wait_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        thread::sleep(Duration::from_millis(30));
    }
    false
}

fn porta_livre() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .expect("porta livre")
}

fn engine() -> anyhow::Result<Arc<Engine>> {
    let mut s = Settings {
        video: VideoFormat::new(320, 180, 30, 1),
        ..Settings::default()
    };
    s.audio.monitor.enabled = false;
    s.stream.destinations[0] = StreamDestination {
        name: "YouTube da igreja".into(),
        url: "rtmp://127.0.0.1:1/live".into(),
        stream_key: CHAVE.into(),
        ..StreamDestination::default()
    };
    let engine = Arc::new(Engine::new(s, None)?);
    for nome in ["Câmera 1", "Câmera 2"] {
        engine.add_capture_input(&CaptureRequest {
            video: Some(VideoChoice::ColorBars),
            audio: AudioChoice::None,
            title: Some(nome.into()),
        })?;
    }
    let modelo = engine.overlay_settings().models[0].id;
    engine.add_title_input(modelo)?;
    Ok(engine)
}

/// Requisição HTTP simples; devolve (status, corpo).
fn http(
    porta: u16,
    metodo: &str,
    caminho: &str,
    cabecalhos: &[&str],
    corpo: &str,
) -> (u16, String) {
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, porta)).expect("conecta");
    s.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let mut req = format!("{metodo} {caminho} HTTP/1.1\r\nHost: localhost\r\n");
    for c in cabecalhos {
        req.push_str(c);
        req.push_str("\r\n");
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n{corpo}", corpo.len()));
    s.write_all(req.as_bytes()).expect("envia");
    let mut resposta = String::new();
    s.read_to_string(&mut resposta).expect("lê");
    let status = resposta
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let corpo = resposta
        .split_once("\r\n\r\n")
        .map(|(_, c)| c.to_owned())
        .unwrap_or_default();
    (status, corpo)
}

const COM_SENHA: &str = "X-Senha: senha-da-api";

fn estado(porta: u16) -> Value {
    let (status, corpo) = http(porta, "GET", "/api/v1/estado", &[COM_SENHA], "");
    assert_eq!(status, 200, "{corpo}");
    serde_json::from_str(&corpo).expect("JSON")
}

fn comando(porta: u16, v: &Value) -> Value {
    let (_, corpo) = http(
        porta,
        "POST",
        "/api/v1/comando",
        &[COM_SENHA],
        &v.to_string(),
    );
    serde_json::from_str(&corpo).expect("JSON")
}

fn ligar(engine: &Engine, porta: u16, tcp: u16) -> anyhow::Result<()> {
    engine.update_settings(|s| {
        s.api.enabled = true;
        s.api.port = porta;
        s.api.password = SENHA.into();
        s.api.vmix_tcp = true;
        s.api.tcp_port = tcp;
    })?;
    Ok(())
}

#[test]
fn api_controls_the_program_over_http_websocket_and_vmix_tcp() -> anyhow::Result<()> {
    let engine = engine()?;
    let api = ApiServer::start(Arc::clone(&engine));
    assert_eq!(api.status(), ApiStatus::Desligada);

    let (porta, tcp) = (porta_livre(), porta_livre());
    ligar(&engine, porta, tcp)?;
    assert!(
        wait_until(Duration::from_secs(5), || matches!(
            api.status(),
            ApiStatus::NoAr { porta: p, tcp: Some(t), .. } if p == porta && t == tcp
        )),
        "a API não subiu: {:?}",
        api.status()
    );

    // Senha: sem ela, 401; com ela (cabeçalho, Basic ou ?senha=), entra.
    let (status, _) = http(porta, "GET", "/api/v1/estado", &[], "");
    assert_eq!(status, 401);
    let (status, _) = http(porta, "GET", "/api/v1/estado", &["X-Senha: errada"], "");
    assert_eq!(status, 401);
    let (status, _) = http(
        porta,
        "GET",
        &format!("/api/v1/estado?senha={SENHA}"),
        &[],
        "",
    );
    assert_eq!(status, 200);

    // Estado: as três entradas, os destinos sem endereço nem chave.
    let e = estado(porta);
    assert_eq!(e["entradas"].as_array().map(Vec::len), Some(3), "{e}");
    assert_eq!(e["entradas"][2]["tipo"], "titulo");
    assert_eq!(e["destinos"][0]["nome"], "YouTube da igreja");
    let tudo = e.to_string();
    assert!(!tudo.contains(CHAVE) && !tudo.contains("rtmp://"), "{tudo}");

    // Comandos da API própria.
    assert_eq!(
        comando(porta, &json!({"comando": "preview", "entrada": 2}))["ok"],
        true
    );
    assert_eq!(comando(porta, &json!({"comando": "corte"}))["ok"], true);
    assert!(wait_until(
        Duration::from_secs(3),
        || estado(porta)["output"] == 2
    ));
    let r = comando(porta, &json!({"comando": "preview", "entrada": 9}));
    assert_eq!(r["ok"], false);
    assert!(
        r["erro"]
            .as_str()
            .is_some_and(|e| e.contains("não há entrada 9")),
        "{r}"
    );
    let (status, corpo) = http(
        porta,
        "GET",
        "/api/v1/comando/texto?entrada=3&campo=nome&valor=Ana%20Lima",
        &[COM_SENHA],
        "",
    );
    assert_eq!(status, 200, "{corpo}");
    assert!(wait_until(
        Duration::from_secs(3),
        || estado(porta)["entradas"][2]["textos"]["nome"] == "Ana Lima"
    ));
    let (status, corpo) = http(porta, "GET", "/api/v1/comandos", &[COM_SENHA], "");
    assert_eq!(status, 200);
    assert!(corpo.contains("overlay_entra"), "{corpo}");

    // vMix pela web: Basic auth (usuário qualquer), Function e XML.
    let basic = "Authorization: Basic dmlzaXRhOnNlbmhhLWRhLWFwaQ=="; // visita:senha-da-api
    let (status, corpo) = http(
        porta,
        "GET",
        "/api/?Function=PreviewInput&Input=1",
        &[basic],
        "",
    );
    assert_eq!(
        (status, corpo.as_str()),
        (200, "Function completed successfully.")
    );
    let (status, xml) = http(porta, "GET", "/api", &[basic], "");
    assert_eq!(status, 200);
    assert!(
        xml.contains("<preview>1</preview><active>2</active>"),
        "{xml}"
    );
    assert!(!xml.contains(CHAVE), "{xml}");
    let (status, _) = http(porta, "GET", "/api/?Function=Voar", &[basic], "");
    assert_eq!(status, 500);

    // TCP do vMix (Companion): versão ao conectar, TALLY, FUNCTION, XML, SUBSCRIBE.
    let s = TcpStream::connect((Ipv4Addr::LOCALHOST, tcp))?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut w = s.try_clone()?;
    let mut r = BufReader::new(s);
    let mut linha = String::new();
    let mut ler = |r: &mut BufReader<TcpStream>| {
        linha.clear();
        r.read_line(&mut linha).expect("linha");
        linha.trim_end().to_owned()
    };
    assert_eq!(ler(&mut r), "VERSION OK 27.0.0.0");
    w.write_all(b"TALLY\r\n")?;
    assert_eq!(ler(&mut r), "TALLY OK 210");
    w.write_all(b"SUBSCRIBE TALLY\r\n")?;
    assert_eq!(ler(&mut r), "SUBSCRIBE OK TALLY");
    assert_eq!(ler(&mut r), "TALLY OK 210");
    w.write_all(b"FUNCTION Cut\r\n")?;
    assert_eq!(ler(&mut r), "FUNCTION OK Completed");
    // Corte: a 1 vai ao ar e a 2 volta para o Preview.
    assert_eq!(ler(&mut r), "TALLY OK 120");
    w.write_all(b"FUNCTION SetText Input=3&SelectedIndex=1&Value=Pastora\r\n")?;
    assert_eq!(ler(&mut r), "FUNCTION OK Completed");
    w.write_all(b"XMLTEXT vmix/inputs/input[3]/text[@name='cargo.Text']\r\n")?;
    assert_eq!(ler(&mut r), "XMLTEXT OK Pastora");
    w.write_all(b"XML\r\n")?;
    let cabecalho = ler(&mut r);
    let tamanho: usize = cabecalho.strip_prefix("XML ").expect("XML n").parse()?;
    let mut xml = vec![0u8; tamanho];
    r.read_exact(&mut xml)?;
    let xml = String::from_utf8(xml)?;
    assert!(
        xml.starts_with("<vmix>") && xml.ends_with("</vmix>\r\n"),
        "{xml}"
    );
    w.write_all(b"QUIT\r\n")?;
    assert_eq!(ler(&mut r), "QUIT OK Bye");

    // WebSocket: olá, estado, comando com resposta e o estado novo em seguida.
    let url = format!("ws://127.0.0.1:{porta}/api/v1/ws?senha={SENHA}");
    let (mut ws, _) = tungstenite::client::connect(url.as_str())?;
    let mut proxima = || -> anyhow::Result<Value> {
        loop {
            if let tungstenite::Message::Text(t) = ws.read()? {
                return Ok(serde_json::from_str(t.as_str())?);
            }
        }
    };
    assert_eq!(proxima()?["tipo"], "ola");
    let primeiro = proxima()?;
    assert_eq!(primeiro["tipo"], "estado");
    assert_eq!(primeiro["estado"]["output"], 1);
    ws.send(tungstenite::Message::text(
        json!({"comando": "preview", "entrada": 3, "id": 5}).to_string(),
    ))?;
    let mut viu_resposta = false;
    let mut viu_preview = false;
    let prazo = Instant::now() + Duration::from_secs(5);
    while Instant::now() < prazo && !(viu_resposta && viu_preview) {
        if let tungstenite::Message::Text(t) = ws.read()? {
            let v: Value = serde_json::from_str(t.as_str())?;
            if v["tipo"] == "resposta" {
                assert_eq!(
                    (v["id"].clone(), v["ok"].clone()),
                    (json!(5), json!(true)),
                    "{v}"
                );
                viu_resposta = true;
            }
            if v["tipo"] == "estado" && v["estado"]["preview"] == 3 {
                viu_preview = true;
            }
        }
    }
    assert!(viu_resposta && viu_preview);
    ws.close(None).ok();

    // Trocar a porta e desligar valem na hora, sem reiniciar.
    let nova = porta_livre();
    engine.update_settings(|s| s.api.port = nova)?;
    assert!(wait_until(Duration::from_secs(5), || matches!(
        api.status(),
        ApiStatus::NoAr { porta: p, .. } if p == nova
    )));
    assert_eq!(http(nova, "GET", "/api/v1", &[COM_SENHA], "").0, 200);
    engine.update_settings(|s| s.api.enabled = false)?;
    assert!(wait_until(Duration::from_secs(5), || api.status()
        == ApiStatus::Desligada));
    assert!(wait_until(Duration::from_secs(5), || TcpStream::connect((
        Ipv4Addr::LOCALHOST,
        nova
    ))
    .is_err()));

    api.shutdown();
    engine.shutdown();
    Ok(())
}

#[test]
fn a_busy_port_is_reported_and_retried() -> anyhow::Result<()> {
    let engine = engine()?;
    let ocupada = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    let porta = ocupada.local_addr()?.port();
    let api = ApiServer::start(Arc::clone(&engine));
    engine.update_settings(|s| {
        s.api.enabled = true;
        s.api.port = porta;
    })?;
    assert!(
        wait_until(Duration::from_secs(5), || matches!(
            api.status(),
            ApiStatus::Erro(ref e) if e.contains(&porta.to_string())
        )),
        "{:?}",
        api.status()
    );
    drop(ocupada);
    // Sem senha, sem TCP: entra sem cabeçalho depois que a porta libera.
    assert!(wait_until(Duration::from_secs(8), || matches!(
        api.status(),
        ApiStatus::NoAr { .. }
    )));
    assert_eq!(http(porta, "GET", "/api/v1/estado", &[], "").0, 200);
    api.shutdown();
    engine.shutdown();
    Ok(())
}
