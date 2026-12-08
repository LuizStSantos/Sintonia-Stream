//! Conversa entre o Sintonia e o programa auxiliar do navegador
//! (`sintonia-navegador`), que roda o Chromium (CEF) num processo separado.
//!
//! O Sintonia abre uma porta TCP só em `127.0.0.1`, inicia o auxiliar com
//! `--porta`, `--chave` e o resto de [`Inicio`], e o auxiliar se conecta:
//!
//! - **auxiliar → Sintonia**: mensagens binárias ([`escrever_video`],
//!   [`escrever_audio`], [`escrever_evento`]; lidas por [`ler`]). A primeira é
//!   sempre `Evento::Ola` com a chave, para ninguém mais na máquina se passar
//!   pelo navegador.
//! - **Sintonia → auxiliar**: um [`Comando`] em JSON por linha.
//!
//! Se a conexão cai, o auxiliar fecha (o Sintonia o reinicia). Nada aqui
//! depende de GStreamer ou do CEF: os dois lados usam este módulo.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

/// Nome do executável do auxiliar (sem `.exe`).
pub const PROGRAMA: &str = "sintonia-navegador";
/// Áudio do navegador: 48 kHz, estéreo, `f32` intercalado.
pub const TAXA_AUDIO: u32 = 48_000;
pub const CANAIS_AUDIO: u32 = 2;
/// Maior lado aceito para a página (8K).
pub const MAIOR_LADO: u32 = 7680;
/// Maior evento JSON aceito.
const MAIOR_EVENTO: usize = 64 * 1024;
/// Maior pacote de áudio aceito (1 s).
const MAIOR_AUDIO: usize = (TAXA_AUDIO * CANAIS_AUDIO) as usize * 4;

const MAGIA: [u8; 4] = *b"SNAV";
const TIPO_VIDEO: u8 = 1;
const TIPO_AUDIO: u8 = 2;
const TIPO_EVENTO: u8 = 3;

/// Teclas modificadoras e botões apertados (mesmos valores do CEF).
pub mod mods {
    pub const SHIFT: u32 = 1 << 1;
    pub const CTRL: u32 = 1 << 2;
    pub const ALT: u32 = 1 << 3;
    pub const BOTAO_ESQUERDO: u32 = 1 << 4;
    pub const BOTAO_MEIO: u32 = 1 << 5;
    pub const BOTAO_DIREITO: u32 = 1 << 6;
    /// Command do Mac.
    pub const COMANDO: u32 = 1 << 7;
}

/// Como abrir a página (vira a linha de comando do auxiliar).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inicio {
    pub url: String,
    pub largura: u32,
    pub altura: u32,
    pub fps: u32,
    /// Fundo transparente (gráficos em HTML por cima do vídeo).
    pub transparente: bool,
}

impl Inicio {
    /// Os argumentos do auxiliar (menos porta, chave e perfil).
    pub fn argumentos(&self) -> Vec<String> {
        let mut a = vec![
            "--url".to_owned(),
            self.url.clone(),
            "--largura".to_owned(),
            self.largura.to_string(),
            "--altura".to_owned(),
            self.altura.to_string(),
            "--fps".to_owned(),
            self.fps.to_string(),
        ];
        if self.transparente {
            a.push("--transparente".to_owned());
        }
        a
    }
}

/// Endereço digitado → URL completa ("youtube.com" → "https://youtube.com").
pub fn completar_url(texto: &str) -> String {
    let t = texto.trim();
    if t.is_empty() {
        return "about:blank".to_owned();
    }
    let tem_esquema = t.contains("://")
        || ["about:", "data:", "file:", "chrome:"]
            .iter()
            .any(|p| t.to_ascii_lowercase().starts_with(p));
    if tem_esquema {
        t.to_owned()
    } else if t.starts_with("localhost") || t.starts_with("127.") {
        format!("http://{t}")
    } else {
        format!("https://{t}")
    }
}

/// O que o Sintonia pede ao navegador.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Comando {
    Navegar {
        url: String,
    },
    Voltar,
    Avancar,
    Recarregar,
    Parar,
    Mouse(Mouse),
    Tecla(Tecla),
    /// Texto digitado (cada caractere vira um evento de caractere).
    Texto {
        texto: String,
    },
    Foco {
        ligado: bool,
    },
    /// Muda o tamanho da página (largura × altura em pixels).
    Tamanho {
        largura: u32,
        altura: u32,
    },
    Sair,
}

impl Comando {
    /// Uma linha JSON (com `\n`).
    pub fn linha(&self) -> String {
        let mut s = serde_json::to_string(self).unwrap_or_else(|_| "{}".to_owned());
        s.push('\n');
        s
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcaoMouse {
    Mover,
    Apertar,
    Soltar,
    /// Roda do mouse (`dx`, `dy` em pixels; positivo = para cima/esquerda).
    Rolar,
    /// O ponteiro saiu da página.
    Saiu,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Botao {
    #[default]
    Esquerdo,
    Meio,
    Direito,
}

/// Um evento de mouse em coordenadas da página.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mouse {
    pub acao: AcaoMouse,
    pub x: i32,
    pub y: i32,
    #[serde(default)]
    pub botao: Botao,
    /// 1 = clique, 2 = duplo clique.
    #[serde(default)]
    pub cliques: i32,
    #[serde(default)]
    pub dx: i32,
    #[serde(default)]
    pub dy: i32,
    /// [`mods`].
    #[serde(default)]
    pub mods: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcaoTecla {
    Apertar,
    Soltar,
}

/// Tecla especial (setas, Enter, Backspace…): `codigo` é o código virtual do
/// Windows (`VK_*`), que o Chromium usa em todos os sistemas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tecla {
    pub acao: AcaoTecla,
    pub codigo: i32,
    #[serde(default)]
    pub mods: u32,
}

/// Situação da página, para a interface (janela Interagir) e a API.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EstadoNavegador {
    pub url: String,
    pub titulo: String,
    pub carregando: bool,
    pub pode_voltar: bool,
    pub pode_avancar: bool,
    /// Último erro da página (some quando ela carrega de novo).
    pub erro: Option<String>,
    /// Tamanho da página em pixels.
    pub largura: u32,
    pub altura: u32,
}

impl EstadoNavegador {
    /// Aplica um evento do auxiliar.
    pub fn aplicar(&mut self, e: &Evento) {
        match e {
            Evento::Ola { .. } => {}
            Evento::Endereco { url } => self.url.clone_from(url),
            Evento::Titulo { titulo } => self.titulo.clone_from(titulo),
            Evento::Carregando {
                carregando,
                pode_voltar,
                pode_avancar,
            } => {
                if *carregando {
                    self.erro = None;
                }
                self.carregando = *carregando;
                self.pode_voltar = *pode_voltar;
                self.pode_avancar = *pode_avancar;
            }
            Evento::Erro { mensagem } => self.erro = Some(mensagem.clone()),
        }
    }
}

/// O que o navegador conta ao Sintonia.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "evento", rename_all = "snake_case")]
pub enum Evento {
    /// Primeira mensagem: a chave recebida na linha de comando.
    Ola {
        chave: String,
    },
    Endereco {
        url: String,
    },
    Titulo {
        titulo: String,
    },
    Carregando {
        carregando: bool,
        pode_voltar: bool,
        pode_avancar: bool,
    },
    /// A página não abriu (sem internet, endereço errado…).
    Erro {
        mensagem: String,
    },
}

/// Uma mensagem do auxiliar.
#[derive(Debug, Clone, PartialEq)]
pub enum Mensagem {
    /// Quadro inteiro em BGRA (alfa não pré-multiplicado).
    Video {
        largura: u32,
        altura: u32,
        bgra: Vec<u8>,
    },
    /// Amostras `f32` intercaladas ([`CANAIS_AUDIO`] canais, [`TAXA_AUDIO`] Hz).
    Audio(Vec<f32>),
    Evento(Evento),
}

fn cabecalho(w: &mut impl Write, tipo: u8, tamanho: usize) -> io::Result<()> {
    let tamanho = u32::try_from(tamanho)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "mensagem grande demais"))?;
    let mut c = [0u8; 12];
    c[..4].copy_from_slice(&MAGIA);
    c[4] = tipo;
    c[8..].copy_from_slice(&tamanho.to_le_bytes());
    w.write_all(&c)
}

/// Quadro BGRA (`bgra.len()` = largura × altura × 4).
pub fn escrever_video(
    w: &mut impl Write,
    largura: u32,
    altura: u32,
    bgra: &[u8],
) -> io::Result<()> {
    if bgra.len() != (largura as usize) * (altura as usize) * 4 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "quadro com tamanho errado",
        ));
    }
    cabecalho(w, TIPO_VIDEO, 8 + bgra.len())?;
    w.write_all(&largura.to_le_bytes())?;
    w.write_all(&altura.to_le_bytes())?;
    w.write_all(bgra)
}

/// Amostras intercaladas.
pub fn escrever_audio(w: &mut impl Write, amostras: &[f32]) -> io::Result<()> {
    let mut bytes = Vec::with_capacity(amostras.len() * 4);
    for a in amostras {
        bytes.extend_from_slice(&a.to_le_bytes());
    }
    cabecalho(w, TIPO_AUDIO, bytes.len())?;
    w.write_all(&bytes)
}

pub fn escrever_evento(w: &mut impl Write, evento: &Evento) -> io::Result<()> {
    let json = serde_json::to_vec(evento).map_err(io::Error::other)?;
    cabecalho(w, TIPO_EVENTO, json.len())?;
    w.write_all(&json)
}

fn invalido(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_owned())
}

/// Lê a próxima mensagem (bloqueia até chegar uma inteira).
pub fn ler(r: &mut impl Read) -> io::Result<Mensagem> {
    let mut c = [0u8; 12];
    r.read_exact(&mut c)?;
    if c[..4] != MAGIA {
        return Err(invalido("conversa fora do formato do navegador"));
    }
    let tamanho = u32::from_le_bytes([c[8], c[9], c[10], c[11]]) as usize;
    match c[4] {
        TIPO_VIDEO => {
            let mut dim = [0u8; 8];
            if tamanho < 8 {
                return Err(invalido("quadro sem dimensões"));
            }
            r.read_exact(&mut dim)?;
            let largura = u32::from_le_bytes([dim[0], dim[1], dim[2], dim[3]]);
            let altura = u32::from_le_bytes([dim[4], dim[5], dim[6], dim[7]]);
            if largura == 0 || altura == 0 || largura > MAIOR_LADO || altura > MAIOR_LADO {
                return Err(invalido("quadro com tamanho fora do limite"));
            }
            let bytes = (largura as usize) * (altura as usize) * 4;
            if tamanho != 8 + bytes {
                return Err(invalido("quadro com tamanho errado"));
            }
            let mut bgra = vec![0u8; bytes];
            r.read_exact(&mut bgra)?;
            Ok(Mensagem::Video {
                largura,
                altura,
                bgra,
            })
        }
        TIPO_AUDIO => {
            if tamanho > MAIOR_AUDIO || !tamanho.is_multiple_of(4) {
                return Err(invalido("pacote de áudio fora do limite"));
            }
            let mut bytes = vec![0u8; tamanho];
            r.read_exact(&mut bytes)?;
            Ok(Mensagem::Audio(
                bytes
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                    .collect(),
            ))
        }
        TIPO_EVENTO => {
            if tamanho > MAIOR_EVENTO {
                return Err(invalido("evento grande demais"));
            }
            let mut json = vec![0u8; tamanho];
            r.read_exact(&mut json)?;
            serde_json::from_slice(&json)
                .map(Mensagem::Evento)
                .map_err(|e| invalido(&format!("evento inválido: {e}")))
        }
        _ => Err(invalido("tipo de mensagem desconhecido")),
    }
}

/// Converte BGRA com alfa pré-multiplicado (como o Chromium pinta) para
/// alfa reto, no lugar.
pub fn despremultiplicar(bgra: &mut [u8]) {
    for px in bgra.chunks_exact_mut(4) {
        let a = u16::from(px[3]);
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((u16::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_go_and_come_back_the_same() {
        let mut buf = Vec::new();
        escrever_evento(
            &mut buf,
            &Evento::Ola {
                chave: "abc".into(),
            },
        )
        .expect("evento");
        escrever_video(&mut buf, 2, 1, &[1, 2, 3, 4, 5, 6, 7, 8]).expect("vídeo");
        escrever_audio(&mut buf, &[0.5, -0.25]).expect("áudio");
        let mut r = buf.as_slice();
        assert_eq!(
            ler(&mut r).expect("1"),
            Mensagem::Evento(Evento::Ola {
                chave: "abc".into()
            })
        );
        assert_eq!(
            ler(&mut r).expect("2"),
            Mensagem::Video {
                largura: 2,
                altura: 1,
                bgra: vec![1, 2, 3, 4, 5, 6, 7, 8]
            }
        );
        assert_eq!(ler(&mut r).expect("3"), Mensagem::Audio(vec![0.5, -0.25]));
        assert!(ler(&mut r).is_err(), "acabou");
    }

    #[test]
    fn garbage_and_oversized_frames_are_refused() {
        assert!(ler(&mut &b"XXXX\x01\0\0\0\0\0\0\0"[..]).is_err());
        let mut buf = Vec::new();
        cabecalho(&mut buf, TIPO_VIDEO, 8).expect("cabeçalho");
        buf.extend_from_slice(&100_000u32.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        assert!(ler(&mut buf.as_slice()).is_err());
    }

    #[test]
    fn commands_are_json_lines() {
        let c = Comando::Mouse(Mouse {
            acao: AcaoMouse::Apertar,
            x: 10,
            y: 20,
            botao: Botao::Direito,
            cliques: 1,
            dx: 0,
            dy: 0,
            mods: mods::SHIFT,
        });
        let linha = c.linha();
        assert!(linha.ends_with('\n'));
        assert!(linha.contains("\"cmd\":\"mouse\""));
        let volta: Comando = serde_json::from_str(linha.trim()).expect("json");
        assert_eq!(volta, c);
        let curto: Comando =
            serde_json::from_str(r#"{"cmd":"mouse","acao":"mover","x":1,"y":2}"#).expect("curto");
        assert!(matches!(
            curto,
            Comando::Mouse(Mouse {
                botao: Botao::Esquerdo,
                ..
            })
        ));
    }

    #[test]
    fn typed_addresses_become_urls() {
        assert_eq!(completar_url("youtube.com"), "https://youtube.com");
        assert_eq!(completar_url(" http://x.y "), "http://x.y");
        assert_eq!(completar_url("localhost:8080/a"), "http://localhost:8080/a");
        assert_eq!(completar_url("about:blank"), "about:blank");
        assert_eq!(completar_url(""), "about:blank");
    }

    #[test]
    fn premultiplied_alpha_is_undone() {
        let mut px = [64, 0, 128, 128, 10, 20, 30, 255, 0, 0, 0, 0];
        despremultiplicar(&mut px);
        assert_eq!(px, [128, 0, 255, 128, 10, 20, 30, 255, 0, 0, 0, 0]);
    }
}
