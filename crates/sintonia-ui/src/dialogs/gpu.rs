//! Configurações → Placa de vídeo: qual placa o programa usa (como o
//! "Graphics Adapter" do vMix), o teste que compara a placa com o processador
//! e o que já está nela (encoders e o mixer). A lista, o teste e a abertura da
//! placa rodam na engine, em segundo plano; aqui só se lê o estado (ADR 0006).

use std::time::Duration;

use egui::{RichText, Ui, vec2};
use sintonia_engine::GpuStatus;
use sintonia_engine::core::gpu::{GpuMode, GpuSettings};
use sintonia_engine::gpu::{GpuAdapter, SelfTestReport, choose};

use super::{choice_card, secondary_button, section};
use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::theme::color;

/// Altura dos cartões de escolha: cabe o nome, o tipo e duas linhas de detalhe (janela estreita).
const CARD_HEIGHT: f32 = 82.0;

pub(super) fn page(ui: &mut Ui, draft: &mut GpuSettings, app: &SintoniaApp) {
    let status = app.engine.gpu_status();
    // Lista na primeira vez que a página abre (nada abre a placa antes disso).
    if status.adapters.is_none() && !status.scanning {
        app.engine.gpu_scan();
    }
    if status.scanning || status.testing || status.mixer_opening {
        ui.ctx().request_repaint_after(Duration::from_millis(150));
    }

    section(ui, "QUAL PLACA USAR");
    hint(
        ui,
        "Na automática o programa usa a placa mais forte (no notebook com Intel e NVIDIA, \
         a NVIDIA). Escolha outra só se precisar; \"Processador\" faz tudo sem a placa.",
    );
    ui.add_space(6.0);
    // Placa que a escolha acima usaria (`None` = processador ou ainda listando).
    let mut target = None;
    match &status.adapters {
        None => busy(ui, "Procurando as placas de vídeo…"),
        Some(adapters) => {
            cards(ui, draft, adapters);
            // Sempre uma linha aqui (aviso ou a placa que vale), para o resto da
            // página não pular ao trocar de cartão.
            let choice = choose(adapters, draft);
            target = choice.index.map(|i| adapters[i].name.clone());
            match (choice.note, &target) {
                (Some(note), _) if draft.mode != GpuMode::Processor => {
                    icon_line(ui, Icon::Warning, color::warning(), color::warning(), &note);
                }
                (_, Some(name)) => icon_line(
                    ui,
                    Icon::Check,
                    color::preview(),
                    color::text(),
                    &format!("Vai usar: {name}."),
                ),
                _ => icon_line(
                    ui,
                    Icon::Check,
                    color::text_dim(),
                    color::text(),
                    "Vai usar só o processador.",
                ),
            }
        }
    }

    super::divider(ui);
    section(ui, "TESTE");
    hint(
        ui,
        "Desenha as transições, as camadas de overlay e o FTB no tamanho do projeto, na \
         placa e no processador, compara o resultado ponto a ponto (também a imagem já \
         preparada para as saídas) e mede um quadro com Fade e uma camada por cima. \
         Testa a escolha acima, mesmo antes de salvar.",
    );
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let can = !status.testing && target.is_some();
        if ui
            .add_enabled_ui(can, |ui| secondary_button(ui, "Testar a placa"))
            .inner
            .clicked()
        {
            app.engine.gpu_self_test(draft.clone());
        }
        if status.testing {
            ui.add(egui::Spinner::new().size(16.0).color(color::accent()));
            ui.label(RichText::new("Testando…").color(color::text_dim()));
        } else if target.is_none() && status.adapters.is_some() {
            ui.label(RichText::new("Sem placa para testar.").color(color::text_dim()));
        }
    });
    if !status.testing {
        last_test(ui, &status);
    }

    super::divider(ui);
    section(ui, "O QUE USA A PLACA");
    icon_line(
        ui,
        Icon::Check,
        color::preview(),
        color::text(),
        "Codificar a transmissão, a gravação e o MultiCorder (NVENC, Quick Sync, AMF): \
         escolha em Saídas e encoders.",
    );
    mixer_line(ui, &status);
    interface_line(ui, &status, app);
    ui.add_space(8.0);
    // Tudo no processador: a janela também fica no OpenGL.
    ui.add_enabled_ui(draft.mode != GpuMode::Processor, |ui| {
        crate::widgets::checkbox(ui, &mut draft.interface, "Interface na placa de vídeo");
    });
    hint(
        ui,
        "A janela desenha na mesma placa do mixer e mostra o Preview e o Output direto \
         dela, sem trazer cada quadro para a memória. Vale ao reabrir o programa; se a \
         placa não abrir a janela, ela reabre sozinha no OpenGL.",
    );
}

/// Onde a janela desenha (só muda ao reabrir o programa).
fn interface_line(ui: &mut Ui, status: &GpuStatus, app: &SintoniaApp) {
    const WHAT: &str = "Desenhar a interface";
    match &app.gpu_monitors {
        Some(gpu) if status.screen_shared => icon_line(
            ui,
            Icon::Check,
            color::preview(),
            color::text(),
            &format!(
                "{WHAT}: na placa {}, com o Preview e o Output direto dela.",
                gpu.adapter_name()
            ),
        ),
        Some(gpu) => icon_line(
            ui,
            Icon::Check,
            color::text_dim(),
            color::text(),
            &format!(
                "{WHAT}: na placa {}. O Preview e o Output passam pela memória enquanto o \
                 mixer não estiver nesta placa.",
                gpu.adapter_name()
            ),
        ),
        None if crate::gpu_screen::forced_opengl() => icon_line(
            ui,
            Icon::Warning,
            color::warning(),
            color::warning(),
            &format!(
                "{WHAT}: no OpenGL, porque a janela não abriu na placa de vídeo (veja o log)."
            ),
        ),
        None => icon_line(
            ui,
            Icon::Check,
            color::text_dim(),
            color::text(),
            &format!("{WHAT}: no OpenGL."),
        ),
    }
}

/// Onde o mixer está desenhando agora (ele muda sozinho ao salvar a escolha).
fn mixer_line(ui: &mut Ui, status: &GpuStatus) {
    const WHAT: &str = "Misturar as entradas (transições, overlays 1–4, FTB) e preparar a \
                        imagem da transmissão, da gravação, do NDI e do SDI";
    if status.mixer_opening {
        busy(ui, &format!("{WHAT}: abrindo a placa…"));
    } else if status.mixer_on_gpu {
        icon_line(
            ui,
            Icon::Check,
            color::preview(),
            color::text(),
            &format!("{WHAT}: na placa {}.", status.mixer_label),
        );
        if status.video_inputs > 0 {
            // Entrelaçados (1080i) que a placa também desentrelaça.
            let interlaced = match status.interlaced_on_gpu {
                0 => String::new(),
                1 => " (1 entrelaçado, desentrelaçado na placa)".to_owned(),
                n => format!(" ({n} entrelaçados, desentrelaçados na placa)"),
            };
            hint(
                ui,
                &format!(
                    "Câmeras e vídeos que a placa converte e ajusta agora: {} de {}{interlaced}. \
                     Os que estão abertos numa janela, no MultiCorder ou numa camada Entrada \
                     do Composer ficam no processador.",
                    status.inputs_on_gpu, status.video_inputs
                ),
            );
        }
        match status.vertical_on_gpu {
            Some(true) => hint(
                ui,
                "Saída vertical 9:16: desenhada na placa (já sai pronta para a transmissão \
                 e a gravação em pé).",
            ),
            Some(false) => hint(ui, "Saída vertical 9:16: desenhada no processador agora."),
            None => {}
        }
    } else if let Some(why) = &status.mixer_error {
        icon_line(
            ui,
            Icon::Warning,
            color::warning(),
            color::warning(),
            &format!("{WHAT}: no processador, porque a placa falhou ({why})."),
        );
    } else {
        icon_line(
            ui,
            Icon::Check,
            color::text_dim(),
            color::text(),
            &format!("{WHAT}: no processador."),
        );
    }
}

/// Cartões: Automática, cada placa e Processador, dois por linha.
fn cards(ui: &mut Ui, draft: &mut GpuSettings, adapters: &[GpuAdapter]) {
    let auto = choose(adapters, &GpuSettings::default());
    let auto_value = auto
        .index
        .map_or("processador".to_owned(), |i| adapters[i].name.clone());
    let mut items: Vec<(GpuSettings, String, Option<String>, String)> = vec![(
        GpuSettings::default(),
        "Automática".to_owned(),
        Some(auto_value),
        "A mais forte deste computador.".to_owned(),
    )];
    for a in adapters {
        let hint = if a.kind == sintonia_engine::gpu::GpuKind::Software {
            format!("{}. Mais lenta que o processador.", a.api)
        } else if a.driver.is_empty() {
            a.api.to_owned()
        } else {
            format!("{} · driver {}", a.api, a.driver)
        };
        items.push((
            GpuSettings::chosen(a.name.clone()),
            a.name.clone(),
            Some(a.kind.label().to_owned()),
            hint,
        ));
    }
    items.push((
        GpuSettings::processor(),
        "Processador".to_owned(),
        Some("sem placa de vídeo".to_owned()),
        "Tudo no processador, sem usar a placa.".to_owned(),
    ));
    if adapters.is_empty() {
        hint(ui, "Nenhuma placa de vídeo encontrada neste computador.");
        ui.add_space(4.0);
    }
    let gap = 8.0;
    let w = ((ui.available_width() - gap) / 2.0).floor();
    for row in items.chunks(2) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (value, title, tag, hint) in row {
                let selected = is_selected(draft, value);
                if choice_card(
                    ui,
                    vec2(w, CARD_HEIGHT),
                    &fit(ui, title, w - 24.0),
                    tag.as_deref(),
                    hint,
                    selected,
                    color::preview(),
                )
                .clicked()
                {
                    // A escolha da placa não mexe na opção da interface.
                    let interface = draft.interface;
                    *draft = value.clone();
                    draft.interface = interface;
                }
            }
        });
        ui.add_space(gap);
    }
}

fn is_selected(draft: &GpuSettings, card: &GpuSettings) -> bool {
    match (draft.mode, card.mode) {
        (GpuMode::Chosen, GpuMode::Chosen) => draft.adapter == card.adapter,
        (a, b) => a == b,
    }
}

/// Corta o nome com "…" para caber no cartão (nomes de placa podem ser
/// longos).
fn fit(ui: &Ui, text: &str, max: f32) -> String {
    let font = crate::theme::forte(13.5);
    let width = |s: &str| {
        ui.fonts_mut(|f| {
            f.layout_no_wrap(s.to_owned(), font.clone(), color::text())
                .size()
                .x
        })
    };
    if width(text) <= max {
        return text.to_owned();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let s: String = chars.iter().collect::<String>() + "…";
        if width(&s) <= max {
            return s;
        }
    }
    "…".to_owned()
}

fn last_test(ui: &mut Ui, status: &GpuStatus) {
    let Some(result) = &status.last_test else {
        return;
    };
    ui.add_space(6.0);
    match result {
        Ok(r) => report(ui, r),
        Err(why) => icon_line(ui, Icon::Warning, color::warning(), color::warning(), why),
    }
}

fn report(ui: &mut Ui, r: &SelfTestReport) {
    let (icon, c, verdict) = if r.passed() {
        (
            Icon::Check,
            color::preview(),
            "Resultado igual ao do processador.".to_owned(),
        )
    } else {
        (
            Icon::Warning,
            color::program(),
            format!(
                "Resultado diferente do processador ({}): avise o suporte e use \
                 \"Processador\".",
                if r.max_diff > sintonia_engine::gpu::TOLERANCE {
                    format!("diferença {} de 255", r.max_diff)
                } else {
                    format!(
                        "diferença {} de 255 nas câmeras e vídeos convertidos e ajustados",
                        r.look_diff
                    )
                }
            ),
        )
    };
    icon_line(
        ui,
        icon,
        c,
        c,
        &format!("{} ({}): {verdict}", r.adapter.name, r.adapter.api),
    );
    ui.add_space(2.0);
    egui::Grid::new("teste-placa")
        .num_columns(2)
        .spacing([16.0, 4.0])
        .show(ui, |ui| {
            super::field_label(ui, "Na placa");
            ui.label(
                RichText::new(format!("{} ms por quadro", ms(r.gpu_ms)))
                    .monospace()
                    .color(color::text()),
            );
            ui.end_row();
            super::field_label(ui, "No processador");
            ui.label(
                RichText::new(format!("{} ms por quadro", ms(r.cpu_ms)))
                    .monospace()
                    .color(color::text()),
            );
            ui.end_row();
            super::field_label(ui, "Tamanho");
            ui.label(
                RichText::new(format!("{}×{}, {} quadros", r.width, r.height, r.frames))
                    .monospace()
                    .color(color::text_dim()),
            );
            ui.end_row();
        });
    hint(
        ui,
        "Um quadro com Fade e uma camada por cima. O tempo da placa conta enviar os quadros \
         e esperar o resultado voltar; no mixer a leitura fica para o quadro seguinte e o \
         processador não espera.",
    );
}

/// "1,25" (vírgula decimal).
fn ms(v: f32) -> String {
    format!("{v:.2}").replace('.', ",")
}

fn busy(ui: &mut Ui, text: &str) {
    ui.horizontal_top(|ui| {
        ui.add(egui::Spinner::new().size(16.0).color(color::accent()));
        ui.add(egui::Label::new(RichText::new(text).color(color::text_dim())).wrap());
    });
}

/// Ícone (na cor `icon_color`) e texto ao lado, quebrando linha se precisar.
fn icon_line(
    ui: &mut Ui,
    icon: Icon,
    icon_color: egui::Color32,
    text_color: egui::Color32,
    text: &str,
) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
        icon.paint(ui.painter(), rect.shrink(1.0), icon_color);
        ui.add(egui::Label::new(RichText::new(text).color(text_color)).wrap());
    });
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(color::text_dim()));
}
