//! Funções do vMix → comandos da API própria.

use sintonia_core::transition::TransitionKind;

use crate::comando::{AcaoNavegador, Ajuste, Comando, Destino, Endereco, camada_valida};

/// Funções do vMix que o Sintonia entende (para a documentação e os testes).
/// `OverlayInputN…` e `TransitionN` valem de 1 a 4.
pub const FUNCOES: &[&str] = &[
    "Cut",
    "CutDirect",
    "ActiveInput",
    "QuickPlay",
    "PreviewInput",
    "PreviewInputNext",
    "PreviewInputPrevious",
    "Fade",
    "Merge",
    "Wipe",
    "Slide",
    "Zoom",
    "CrossZoom",
    "Transition1",
    "FadeToBlack",
    "SetFader",
    "OverlayInput1",
    "OverlayInput1In",
    "OverlayInput1Out",
    "OverlayInput1Off",
    "PreviewOverlayInput1",
    "OverlayInputAllOff",
    "Play",
    "Pause",
    "PlayPause",
    "Restart",
    "SetPosition",
    "Loop",
    "LoopOn",
    "LoopOff",
    "SetVolume",
    "Audio",
    "AudioOn",
    "AudioOff",
    "SetMasterVolume",
    "MasterAudio",
    "MasterAudioON",
    "MasterAudioOFF",
    "StartRecording",
    "StopRecording",
    "StartStopRecording",
    "StartStreaming",
    "StopStreaming",
    "StartStopStreaming",
    "StartMultiCorder",
    "StopMultiCorder",
    "StartStopMultiCorder",
    "StartExternal",
    "StopExternal",
    "StartStopExternal",
    "StartPlayList",
    "StopPlayList",
    "NextPlayListEntry",
    "PreviousPlayListEntry",
    "SelectPlayList",
    "SetText",
    "BrowserNavigate",
    "BrowserBack",
    "BrowserForward",
    "BrowserReload",
];

/// Efeitos de transição do vMix → o efeito mais parecido do Sintonia.
fn efeito(nome: &str) -> Option<TransitionKind> {
    Some(match nome {
        "fade" | "merge" => TransitionKind::Fade,
        "wipe"
        | "wipereverse"
        | "verticalwipe"
        | "verticalwipereverse"
        | "barndoor"
        | "rollerdoor" => TransitionKind::Wipe,
        "slide" | "slidereverse" | "verticalslide" | "verticalslidereverse" | "fly" => {
            TransitionKind::Slide
        }
        "zoom" | "crosszoom" | "flyrotate" | "cube" | "cubezoom" => TransitionKind::Zoom,
        _ => return None,
    })
}

/// Traduz uma função do vMix para o comando equivalente.
pub fn comando(funcao: &str, param: &dyn Fn(&str) -> Option<String>) -> Result<Comando, String> {
    let f = funcao.trim().to_ascii_lowercase();
    if f.is_empty() {
        return Err("falta Function".into());
    }
    // O Sintonia tem um só mix (o vMix numera os outros a partir de 1).
    if param("Mix").is_some_and(|m| !matches!(m.trim(), "" | "0" | "1")) {
        return Err("o Sintonia tem um só mix (use Mix=0 ou deixe sem)".into());
    }
    let entrada = || param("Input").as_deref().and_then(super::entrada);
    let precisa_entrada = || entrada().ok_or_else(|| format!("{funcao} precisa de Input"));
    let valor = || {
        param("Value")
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| format!("{funcao} precisa de Value"))
    };
    let ajuste = || -> Result<Ajuste, String> {
        let v = valor()?;
        Ajuste::ler(&v).ok_or_else(|| format!("Value inválido: \"{v}\""))
    };
    // StartStreaming&Value=0 → Stream 1 (o vMix conta do zero).
    let destino = || {
        param("Value")
            .and_then(|v| v.trim().parse::<usize>().ok())
            .map(Destino::Indice)
    };

    if let Some(kind) = efeito(&f) {
        return Ok(Comando::Transicao {
            efeito: kind,
            duracao_ms: param("Duration").and_then(|d| d.trim().parse().ok()),
            entrada: entrada(),
        });
    }
    if let Some(n) = f
        .strip_prefix("transition")
        .and_then(|n| n.parse::<usize>().ok())
    {
        return if (1..=4).contains(&n) {
            Ok(Comando::BotaoTransicao(n))
        } else {
            Err(format!(
                "o Sintonia tem 4 botões de transição (pedido o {n})"
            ))
        };
    }
    if let Some(resto) = f.strip_prefix("previewoverlayinput")
        && let Ok(n) = resto.parse::<usize>()
    {
        return Ok(Comando::OverlayPreview {
            camada: camada_valida(n)?,
            entrada: precisa_entrada()?,
        });
    }
    if let Some(resto) = f.strip_prefix("overlayinput")
        && resto != "alloff"
    {
        let digitos = resto.chars().take_while(char::is_ascii_digit).count();
        let n: usize = resto[..digitos]
            .parse()
            .map_err(|_| format!("função do vMix não suportada: {funcao}"))?;
        let camada = camada_valida(n)?;
        return match &resto[digitos..] {
            "" => Ok(Comando::OverlayAlterna {
                camada,
                entrada: precisa_entrada()?,
            }),
            "in" => Ok(Comando::OverlayEntra {
                camada,
                entrada: precisa_entrada()?,
            }),
            "out" | "off" => Ok(Comando::OverlaySai { camada }),
            _ => Err(format!("função do vMix não suportada: {funcao}")),
        };
    }

    Ok(match f.as_str() {
        "cut" | "cutdirect" => Comando::Corte { entrada: entrada() },
        "activeinput" => Comando::Corte {
            entrada: Some(precisa_entrada()?),
        },
        "quickplay" => Comando::QuickPlay { entrada: entrada() },
        "previewinput" => Comando::Preview(precisa_entrada()?),
        "previewinputnext" => Comando::PreviewProxima,
        "previewinputprevious" => Comando::PreviewAnterior,
        "fadetoblack" => Comando::FadeToBlack,
        // T-bar do vMix: 0 a 255.
        "setfader" => Comando::TBar(
            valor()?
                .trim()
                .parse::<f32>()
                .map_err(|_| "SetFader vai de 0 a 255".to_owned())?
                .clamp(0.0, 255.0)
                / 255.0,
        ),
        "overlayinputalloff" => Comando::OverlaysSaem,
        "play" => Comando::Tocar(entrada()),
        "pause" => Comando::Pausar(entrada()),
        "playpause" => Comando::TocarPausar(entrada()),
        "restart" => Comando::Reiniciar(entrada()),
        "setposition" => Comando::Posicao {
            entrada: entrada(),
            ms: valor()?
                .trim()
                .parse::<f64>()
                .map_err(|_| "SetPosition precisa de Value em milissegundos".to_owned())?
                .max(0.0) as u64,
        },
        "loop" => Comando::Loop {
            entrada: entrada(),
            ligado: None,
        },
        "loopon" => Comando::Loop {
            entrada: entrada(),
            ligado: Some(true),
        },
        "loopoff" => Comando::Loop {
            entrada: entrada(),
            ligado: Some(false),
        },
        // Volume do vMix: 0 a 100 (100 = normal), "+=5"/"-=5" ajusta.
        "setvolume" => Comando::Volume {
            entrada: entrada(),
            ajuste: ajuste()?,
        },
        // "Audio" do vMix é o som ligado: AudioOn = não mudo.
        "audio" => Comando::Mudo {
            entrada: entrada(),
            ligado: None,
        },
        "audioon" => Comando::Mudo {
            entrada: entrada(),
            ligado: Some(false),
        },
        "audiooff" => Comando::Mudo {
            entrada: entrada(),
            ligado: Some(true),
        },
        "setmastervolume" => Comando::MasterVolume(ajuste()?),
        "masteraudio" => Comando::MasterMudo(None),
        "masteraudioon" => Comando::MasterMudo(Some(false)),
        "masteraudiooff" => Comando::MasterMudo(Some(true)),
        "startrecording" => Comando::Gravar(Some(true)),
        "stoprecording" => Comando::Gravar(Some(false)),
        "startstoprecording" => Comando::Gravar(None),
        "startstreaming" => Comando::Transmitir {
            ligado: Some(true),
            destino: destino(),
        },
        "stopstreaming" => Comando::Transmitir {
            ligado: Some(false),
            destino: destino(),
        },
        "startstopstreaming" => Comando::Transmitir {
            ligado: None,
            destino: destino(),
        },
        "startmulticorder" => Comando::MultiCorder(Some(true)),
        "stopmulticorder" => Comando::MultiCorder(Some(false)),
        "startstopmulticorder" => Comando::MultiCorder(None),
        "startexternal" => Comando::Externa {
            ligado: Some(true),
            saida: None,
        },
        "stopexternal" => Comando::Externa {
            ligado: Some(false),
            saida: None,
        },
        "startstopexternal" => Comando::Externa {
            ligado: None,
            saida: None,
        },
        "startplaylist" => Comando::PlaylistIniciar(None),
        "stopplaylist" => Comando::PlaylistParar,
        "nextplaylistentry" => Comando::PlaylistProximo,
        "previousplaylistentry" => Comando::PlaylistAnterior,
        "selectplaylist" => Comando::PlaylistEscolher(valor()?),
        "browsernavigate" => Comando::Navegador {
            entrada: entrada(),
            acao: AcaoNavegador::Abrir(Endereco(valor()?)),
        },
        "browserback" => Comando::Navegador {
            entrada: entrada(),
            acao: AcaoNavegador::Voltar,
        },
        "browserforward" => Comando::Navegador {
            entrada: entrada(),
            acao: AcaoNavegador::Avancar,
        },
        "browserreload" => Comando::Navegador {
            entrada: entrada(),
            acao: AcaoNavegador::Recarregar,
        },
        // SelectedName "Nome.Text" → campo {nome}. Sem nome, `executar`
        // resolve o SelectedIndex (campo vazio aqui).
        "settext" => Comando::Texto {
            entrada: entrada(),
            campo: param("SelectedName")
                .map(|n| {
                    let n = n.trim();
                    let sem = n
                        .len()
                        .checked_sub(5)
                        .filter(|&i| n.is_char_boundary(i) && n[i..].eq_ignore_ascii_case(".text"));
                    sem.map_or(n, |i| &n[..i]).to_owned()
                })
                .unwrap_or_default(),
            valor: param("Value").unwrap_or_default(),
        },
        _ => return Err(format!("função do vMix não suportada: {funcao}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comando::Entrada;
    use std::collections::HashMap;

    fn com(funcao: &str, pares: &[(&str, &str)]) -> Result<Comando, String> {
        let mapa: HashMap<String, String> = pares
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), (*v).to_owned()))
            .collect();
        comando(funcao, &|k| mapa.get(&k.to_ascii_lowercase()).cloned())
    }

    #[test]
    fn browser_functions_and_url_stays_out_of_logs() {
        let c = com(
            "BrowserNavigate",
            &[
                ("Input", "2"),
                ("Value", "https://painel.exemplo.com/p?token=SEGREDO"),
            ],
        );
        assert_eq!(
            c,
            Ok(Comando::Navegador {
                entrada: Some(Entrada::Numero(2)),
                acao: AcaoNavegador::Abrir(Endereco(
                    "https://painel.exemplo.com/p?token=SEGREDO".into()
                )),
            })
        );
        let log = format!("{c:?}");
        assert!(log.contains("painel.exemplo.com"), "{log}");
        assert!(!log.contains("SEGREDO") && !log.contains("/p"), "{log}");
        assert_eq!(
            com("BrowserReload", &[("Input", "Página")]),
            Ok(Comando::Navegador {
                entrada: Some(Entrada::Nome("Página".into())),
                acao: AcaoNavegador::Recarregar,
            })
        );
    }

    #[test]
    fn vmix_functions_become_our_commands() {
        assert_eq!(
            com("Cut", &[("Input", "2")]),
            Ok(Comando::Corte {
                entrada: Some(Entrada::Numero(2))
            })
        );
        assert_eq!(
            com("Merge", &[("Duration", "800")]),
            Ok(Comando::Transicao {
                efeito: TransitionKind::Fade,
                duracao_ms: Some(800),
                entrada: None
            })
        );
        assert_eq!(
            com("OverlayInput2In", &[("Input", "Logo")]),
            Ok(Comando::OverlayEntra {
                camada: 2,
                entrada: Entrada::Nome("Logo".into())
            })
        );
        assert_eq!(
            com("OverlayInput3Out", &[]),
            Ok(Comando::OverlaySai { camada: 3 })
        );
        assert!(com("OverlayInput6", &[("Input", "1")]).is_err());
        assert_eq!(com("SetFader", &[("Value", "255")]), Ok(Comando::TBar(1.0)));
        assert_eq!(
            com("AudioOff", &[("Input", "1")]),
            Ok(Comando::Mudo {
                entrada: Some(Entrada::Numero(1)),
                ligado: Some(true)
            })
        );
        assert_eq!(
            com("StartStreaming", &[("Value", "1")]),
            Ok(Comando::Transmitir {
                ligado: Some(true),
                destino: Some(Destino::Indice(1))
            })
        );
        assert_eq!(
            com(
                "SetText",
                &[
                    ("Input", "3"),
                    ("SelectedName", "Nome.Text"),
                    ("Value", "Ana")
                ]
            ),
            Ok(Comando::Texto {
                entrada: Some(Entrada::Numero(3)),
                campo: "Nome".into(),
                valor: "Ana".into()
            })
        );
        assert!(com("Cut", &[("Mix", "2")]).is_err());
        assert!(com("Voar", &[]).is_err());
    }

    #[test]
    fn every_listed_function_is_known() {
        for f in FUNCOES {
            if let Err(e) = com(f, &[]) {
                assert!(!e.starts_with("função do vMix não suportada"), "{f}: {e}");
            }
        }
    }
}
