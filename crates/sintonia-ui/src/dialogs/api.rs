//! Página "Controle remoto (API)" da janela Configurações: liga a API
//! (HTTP/WebSocket), porta, senha, o TCP no formato do vMix (Companion/Stream
//! Deck) e mostra os endereços e a situação. Salvar aplica na hora; quem sobe
//! e derruba os servidores é o `ApiServer` (fora da thread da interface).

use egui::{DragValue, Grid, RichText, TextEdit, Ui};
use sintonia_api::ApiStatus;
use sintonia_engine::core::api::ApiSettings;

use super::{field_label, section, status_dot, status_frame};
use crate::icons::Icon;
use crate::theme::color;
use crate::widgets::{checkbox, icon_button};

/// Rascunho da página (vai para `Settings::api` ao salvar).
pub(crate) struct ApiPanel {
    pub(crate) draft: ApiSettings,
    show_password: bool,
}

impl ApiPanel {
    pub(crate) fn new(api: &ApiSettings) -> Self {
        Self {
            draft: api.clone(),
            show_password: false,
        }
    }

    pub(crate) fn page(&mut self, ui: &mut Ui, status: &ApiStatus, saved: &ApiSettings) {
        status_card(ui, status, saved);
        ui.add_space(12.0);

        section(ui, "API (HTTP E WEBSOCKET)");
        ui.add_space(4.0);
        checkbox(
            ui,
            &mut self.draft.enabled,
            "Ligar a API: outros computadores da rede local controlam o Sintonia",
        );
        ui.add_space(6.0);
        let d = &mut self.draft;
        Grid::new("api_http")
            .num_columns(2)
            .spacing([16.0, 10.0])
            .show(ui, |ui| {
                field_label(ui, "Porta");
                ui.add(DragValue::new(&mut d.port).range(1024..=65535).speed(1));
                ui.end_row();

                field_label(ui, "Senha");
                ui.horizontal(|ui| {
                    ui.add(
                        TextEdit::singleline(&mut d.password)
                            .password(!self.show_password)
                            .hint_text("vazia = sem senha")
                            .desired_width(240.0),
                    );
                    let fill = self.show_password.then(color::border);
                    if icon_button(ui, Icon::Eye, "Mostrar/ocultar a senha", fill).clicked() {
                        self.show_password = !self.show_password;
                    }
                });
                ui.end_row();
            });
        if d.enabled && !d.has_password() {
            ui.add_space(4.0);
            warning(
                ui,
                "Sem senha, qualquer pessoa na rede pode cortar, transmitir e gravar.",
            );
        }

        ui.add_space(14.0);
        section(ui, "COMPANION / STREAM DECK (FORMATO DO VMIX)");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            checkbox(ui, &mut d.vmix_tcp, "TCP no formato do vMix, porta");
            ui.add_enabled(
                d.vmix_tcp,
                DragValue::new(&mut d.tcp_port).range(1024..=65535).speed(1),
            );
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "No Companion, use o módulo do vMix com o endereço deste computador. A web do \
                 vMix (/api?Function=…) funciona sempre que a API está ligada, com a senha acima.",
            )
            .color(color::text_dim()),
        );
        if d.vmix_tcp {
            ui.add_space(4.0);
            warning(
                ui,
                "O TCP do vMix não tem senha: só ligue numa rede em que você confia.",
            );
        }
        if d.vmix_tcp && d.tcp_port == d.port {
            ui.add_space(4.0);
            warning(ui, "Use portas diferentes para a API e para o TCP do vMix.");
        }

        ui.add_space(14.0);
        section(ui, "COMO USAR");
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Estado: GET /api/v1/estado · Comandos: POST /api/v1/comando \
                 {\"comando\": \"corte\"} · Lista: /api/v1/comandos · Ao vivo: WebSocket \
                 /api/v1/ws. Guia completo: docs/API.md no GitHub do projeto (link na página \
                 Sobre). A chave de transmissão nunca sai pela API.",
            )
            .color(color::text_dim()),
        );
    }
}

fn warning(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        crate::widgets::icon_label(ui, Icon::Warning, 14.0, color::warning());
        ui.label(RichText::new(text).color(color::warning()));
    });
}

/// Situação atual + endereços para copiar.
fn status_card(ui: &mut Ui, status: &ApiStatus, saved: &ApiSettings) {
    status_frame(ui, |ui| {
        ui.set_width(ui.available_width());
        let (dot, title, detail) = match status {
            ApiStatus::Desligada => (
                color::text_faint(),
                "Desligada".to_owned(),
                "Ligue abaixo e clique em Salvar.".to_owned(),
            ),
            ApiStatus::NoAr {
                porta,
                tcp,
                conexoes,
                ..
            } => (
                color::preview(),
                "No ar".to_owned(),
                format!(
                    "porta {porta}{}{} · {}",
                    tcp.map(|t| format!(" · TCP do vMix {t}"))
                        .unwrap_or_default(),
                    if saved.has_password() {
                        " · com senha"
                    } else {
                        " · sem senha"
                    },
                    match conexoes {
                        0 => "nenhuma conexão".to_owned(),
                        1 => "1 conexão".to_owned(),
                        n => format!("{n} conexões"),
                    }
                ),
            ),
            ApiStatus::Erro(e) => (
                color::warning(),
                "Não subiu".to_owned(),
                format!("{e} — tentando de novo"),
            ),
        };
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 16.0), egui::Sense::hover());
            status_dot(ui, rect.center(), dot);
            ui.label(RichText::new(title).strong().color(color::text()));
            ui.label(RichText::new(detail).color(color::text_dim()));
        });
        if let ApiStatus::NoAr {
            porta,
            enderecos,
            aviso,
            ..
        } = status
        {
            if let Some(a) = aviso {
                warning(ui, a);
            }
            ui.add_space(4.0);
            let host = enderecos
                .first()
                .map_or_else(|| "127.0.0.1".to_owned(), ToString::to_string);
            if enderecos.is_empty() {
                ui.label(
                    RichText::new("Sem rede: só este computador acessa (127.0.0.1).")
                        .color(color::text_dim()),
                );
            }
            Grid::new("api_enderecos")
                .num_columns(3)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    for (rotulo, url) in [
                        ("API", format!("http://{host}:{porta}/api/v1")),
                        ("WebSocket", format!("ws://{host}:{porta}/api/v1/ws")),
                        ("Web do vMix", format!("http://{host}:{porta}/api")),
                    ] {
                        field_label(ui, rotulo);
                        ui.label(RichText::new(&url).monospace().color(color::text()));
                        if icon_button(ui, Icon::Copy, "Copiar o endereço", None).clicked() {
                            ui.ctx().copy_text(url);
                        }
                        ui.end_row();
                    }
                });
        }
    });
}
