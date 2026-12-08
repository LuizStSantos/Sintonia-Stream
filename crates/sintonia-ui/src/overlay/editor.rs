//! Editor de título (como o Title Editor do vMix): o texto de cada campo da
//! entrada, "Ao vivo" (muda na hora) e a ligação de campos a fontes de dados.

use std::collections::BTreeMap;

use egui::{Align, ComboBox, Layout, RichText, ScrollArea, Sense, Ui, vec2};
use sintonia_engine::TitleFields;
use sintonia_engine::core::InputId;
use sintonia_engine::core::overlay::FieldBinding;

use crate::app::SintoniaApp;
use crate::dialogs::{field_label, primary_button, secondary_button};
use crate::icons::Icon;
use crate::kit;
use crate::theme::{self, color};
use crate::widgets::icon_button;

const FIELDS_W: f32 = 470.0;
const PREVIEW_W: f32 = 320.0;

/// Editor de título aberto.
#[derive(Debug)]
pub(crate) struct TitleEditor {
    id: InputId,
    /// Texto em edição (com "Ao vivo" desligado só vai para o título ao Aplicar).
    typed: Option<BTreeMap<String, String>>,
    live: bool,
}

impl TitleEditor {
    pub(crate) fn new(id: InputId) -> Self {
        Self {
            id,
            typed: None,
            live: true,
        }
    }
}

impl SintoniaApp {
    pub(crate) fn title_editor_window(&mut self, ctx: &egui::Context) {
        let Some(mut editor) = self.overlay.editor.take() else {
            return;
        };
        let Some(fields) = self.engine.title_fields(editor.id) else {
            return; // a entrada foi fechada
        };
        let typed = editor.typed.get_or_insert_with(|| fields.typed.clone());
        let mut typed_now = typed.clone();
        let mut open = true;
        let mut close = false;
        let title = self.input_title(editor.id).unwrap_or_default();
        // Título numa camada travada: só a automação muda os textos.
        let locked_layer =
            self.snapshot.mixer.overlays.iter().position(|o| {
                o.locked && (o.input == Some(editor.id) || o.preview == Some(editor.id))
            });
        egui::Window::new(
            RichText::new(format!("Editor de título — {title}"))
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .id(egui::Id::unique(("editor-titulo", editor.id.raw())))
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .collapsible(false)
        .resizable(false)
        .fixed_size([FIELDS_W + PREVIEW_W + 30.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            if self.locked {
                ui.disable();
            }
            ui.horizontal(|ui| {
                // Onde o título está agora (como a tally da caixa dele).
                let mixer = &self.snapshot.mixer;
                let on_air = mixer.program == Some(editor.id)
                    || mixer.overlays.iter().any(|o| o.input == Some(editor.id));
                let on_preview = mixer.preview == Some(editor.id)
                    || mixer.overlays.iter().any(|o| o.preview == Some(editor.id));
                if on_air {
                    kit::status_pill(ui, "NO AR", color::program(), true);
                } else if on_preview {
                    kit::status_pill(ui, "NO PREVIEW", color::preview(), false);
                } else {
                    kit::status_pill(ui, "FORA DO AR", color::text_dim(), false);
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("Modelo: {}", fields.model_name))
                        .color(color::text_dim()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (fill, text) = if editor.live {
                        // Azul: "ao vivo" aqui é editar em tempo real, não "no ar" (vermelho).
                        (Some(color::info()), "Ao vivo: ligado")
                    } else {
                        (None, "Ao vivo: desligado")
                    };
                    if crate::widgets::labeled_button(
                        ui,
                        Some(Icon::Broadcast),
                        text,
                        vec2(170.0, 30.0),
                        fill,
                        true,
                    )
                    .on_hover_text(
                        "Ligado: o que você digita aparece no título na hora (também no ar). \
                         Desligado: só ao clicar em Aplicar.",
                    )
                    .clicked()
                    {
                        editor.live = !editor.live;
                    }
                    if crate::widgets::labeled_button(
                        ui,
                        Some(Icon::TextT),
                        "Editar o modelo…",
                        vec2(150.0, 30.0),
                        None,
                        true,
                    )
                    .on_hover_text("Abre o modelo deste título no Composer")
                    .clicked()
                    {
                        self.open_composer(Some(fields.model_id));
                    }
                });
            });
            ui.add_space(8.0);
            if let Some(ch) = locked_layer {
                ui.label(
                    RichText::new(format!(
                        "Na camada {}, que está travada: só a automação muda os textos \
                         (destrave em Configurações → Camadas de overlay).",
                        ch + 1
                    ))
                    .color(color::warning()),
                );
                ui.add_space(6.0);
            }
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(FIELDS_W, 360.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        if locked_layer.is_some() {
                            ui.disable();
                        }
                        self.editor_fields(ui, editor.id, &fields, &mut typed_now);
                    },
                );
                ui.add_space(12.0);
                ui.allocate_ui_with_layout(
                    vec2(PREVIEW_W, 360.0),
                    Layout::top_down(Align::Min),
                    |ui| self.editor_preview(ui, editor.id, &fields),
                );
            });
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Coloque o título no ar pelos botões 1–4 da caixa dele.")
                        .size(12.0)
                        .color(color::text_dim()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if secondary_button(ui, "Fechar").clicked() {
                        close = true;
                    }
                    if !editor.live
                        && locked_layer.is_none()
                        && primary_button(ui, "Aplicar").clicked()
                        && let Err(e) = self.engine.set_title_text(editor.id, typed_now.clone())
                    {
                        self.toasts.error(format!("Título: {e}"));
                    }
                });
            });
        });
        let changed = editor.typed.as_ref() != Some(&typed_now);
        if changed
            && editor.live
            && let Err(e) = self.engine.set_title_text(editor.id, typed_now.clone())
        {
            self.toasts.error(format!("Título: {e}"));
        }
        editor.typed = Some(typed_now);
        if open && !close {
            self.overlay.editor = Some(editor);
        }
    }

    /// Um bloco por campo: texto (ou o valor da fonte) e a ligação a uma fonte.
    fn editor_fields(
        &mut self,
        ui: &mut Ui,
        id: InputId,
        fields: &TitleFields,
        typed: &mut BTreeMap<String, String>,
    ) {
        kit::column_header(ui, "CAMPOS", Some(fields.fields.len()));
        ui.add_space(4.0);
        if fields.fields.is_empty() {
            ui.label(
                RichText::new(
                    "Este modelo não tem campos {nome}: o texto é fixo (edite no Composer).",
                )
                .color(color::text_dim()),
            );
            return;
        }
        let sources: Vec<(u32, String)> = self
            .engine
            .overlay_settings()
            .sources
            .into_iter()
            .map(|s| (s.id, s.name))
            .collect();
        ScrollArea::vertical()
            .id_salt("campos-titulo")
            .max_height(340.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for field in &fields.fields {
                    let binding = fields.bindings.get(field).cloned();
                    kit::card(false)
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(FIELDS_W - 30.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("{{{field}}}")).monospace().strong(),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    self.binding_combos(ui, id, field, binding.as_ref(), &sources);
                                });
                            });
                            match &binding {
                                Some(b) => self.bound_field(ui, id, field, b, fields, &sources),
                                None => {
                                    let text = typed.entry(field.clone()).or_default();
                                    ui.add(
                                        egui::TextEdit::singleline(text)
                                            .desired_width(f32::INFINITY)
                                            .char_limit(1000),
                                    );
                                }
                            }
                        });
                    ui.add_space(4.0);
                }
            });
    }

    /// Campo ligado a uma fonte: o valor é a linha escolhida, e clicar nele
    /// abre a lista das linhas (com busca) para escolher outra direto.
    fn bound_field(
        &mut self,
        ui: &mut Ui,
        id: InputId,
        field: &str,
        binding: &FieldBinding,
        fields: &TitleFields,
        sources: &[(u32, String)],
    ) {
        let status = self
            .engine
            .data_status(binding.source)
            .filter(|s| !s.records.rows.is_empty());
        let Some(status) = status else {
            let mut shown = fields.values.get(field).cloned().unwrap_or_default();
            ui.add_enabled(
                false,
                egui::TextEdit::singleline(&mut shown)
                    .desired_width(f32::INFINITY)
                    .hint_text("a fonte ainda não tem linhas"),
            );
            return;
        };
        let name = sources
            .iter()
            .find(|(i, _)| *i == binding.source)
            .map_or("", |(_, n)| n.as_str());
        let (response, picked) = super::rows::row_picker(
            ui,
            ("linha-campo", id.raw(), field),
            &status.records,
            status.selected_row,
            Some(&binding.column),
            ui.available_width(),
        );
        response.on_hover_text(format!(
            "Clique para escolher a linha. Ela vale para todos os campos ligados à fonte \
             {name} (é o mesmo registro)."
        ));
        if let Some(row) = picked {
            self.engine.data_select_row(binding.source, row);
        }
    }

    /// "Digitado" ou "Fonte: X" + coluna.
    fn binding_combos(
        &mut self,
        ui: &mut Ui,
        id: InputId,
        field: &str,
        binding: Option<&FieldBinding>,
        sources: &[(u32, String)],
    ) {
        // Coluna (direita para a esquerda: aparece depois da fonte).
        if let Some(b) = binding {
            let columns = self
                .engine
                .data_status(b.source)
                .map(|s| s.records.columns.clone())
                .unwrap_or_default();
            let mut column = b.column.clone();
            ComboBox::from_id_salt(("coluna-campo", field))
                .width(120.0)
                .selected_text(if column.is_empty() {
                    "coluna".to_owned()
                } else {
                    column.clone()
                })
                .show_ui(ui, |ui| {
                    if columns.is_empty() {
                        ui.label(RichText::new("sem dados ainda").color(color::text_dim()));
                    }
                    for c in &columns {
                        ui.selectable_value(&mut column, c.clone(), c);
                    }
                });
            if column != b.column
                && let Err(e) = self.engine.set_title_binding(
                    id,
                    field,
                    Some(FieldBinding {
                        source: b.source,
                        column,
                    }),
                )
            {
                self.toasts.error(format!("Título: {e}"));
            }
        }
        let mut source = binding.map(|b| b.source);
        let label = source
            .and_then(|s| sources.iter().find(|(i, _)| *i == s))
            .map_or("Digitado".to_owned(), |(_, n)| format!("Fonte: {n}"));
        ComboBox::from_id_salt(("fonte-campo", field))
            .width(150.0)
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut source, None, "Digitado");
                for (sid, name) in sources {
                    ui.selectable_value(&mut source, Some(*sid), format!("Fonte: {name}"));
                }
            });
        if source != binding.map(|b| b.source) {
            let new = source.map(|s| {
                // Coluna com o mesmo nome do campo, se a fonte tiver.
                let columns = self
                    .engine
                    .data_status(s)
                    .map(|st| st.records.columns.clone())
                    .unwrap_or_default();
                let column = columns
                    .iter()
                    .find(|c| c.eq_ignore_ascii_case(field))
                    .or_else(|| columns.first())
                    .cloned()
                    .unwrap_or_else(|| field.to_owned());
                FieldBinding { source: s, column }
            });
            if let Err(e) = self.engine.set_title_binding(id, field, new) {
                self.toasts.error(format!("Título: {e}"));
            }
        }
        if sources.is_empty() && binding.is_none() {
            ui.label(
                RichText::new("sem fontes")
                    .size(11.0)
                    .color(color::text_faint()),
            );
        }
    }

    /// Miniatura do título e as linhas das fontes ligadas.
    fn editor_preview(&mut self, ui: &mut Ui, id: InputId, fields: &TitleFields) {
        kit::column_header(ui, "PRÉVIA", None);
        ui.add_space(6.0);
        let (rect, _) =
            ui.allocate_exact_size(vec2(PREVIEW_W, PREVIEW_W * 9.0 / 16.0), Sense::hover());
        let mixer = &self.snapshot.mixer;
        let tally = if mixer.program == Some(id)
            || mixer.overlays.iter().any(|o| o.input == Some(id))
        {
            Some(color::program())
        } else if mixer.preview == Some(id) || mixer.overlays.iter().any(|o| o.preview == Some(id))
        {
            Some(color::preview())
        } else {
            None
        };
        kit::video_thumb(ui, rect, self.textures.thumb(id), tally, Icon::TextT);
        ui.add_space(10.0);
        let mut used: Vec<u32> = fields.bindings.values().map(|b| b.source).collect();
        used.sort_unstable();
        used.dedup();
        if used.is_empty() {
            ui.label(
                RichText::new(
                    "Ligue um campo a uma fonte de dados (planilha, RSS, JSON) para trocar o texto \
                     linha a linha.",
                )
                .size(12.0)
                .color(color::text_dim()),
            );
            if ui.button("Fontes de dados…").clicked() {
                self.open_sources();
            }
            return;
        }
        let names: Vec<(u32, String)> = self
            .engine
            .overlay_settings()
            .sources
            .into_iter()
            .map(|s| (s.id, s.name))
            .collect();
        for src in used {
            let name = names
                .iter()
                .find(|(i, _)| *i == src)
                .map_or("fonte apagada", |(_, n)| n.as_str())
                .to_owned();
            let status = self.engine.data_status(src);
            let total = status.as_ref().map_or(0, |s| s.records.rows.len());
            let row = status.as_ref().map_or(0, |s| s.selected_row);
            let lines = if total == 1 { "linha" } else { "linhas" };
            field_label(ui, &format!("Fonte {name} · {total} {lines}"));
            ui.horizontal(|ui| {
                if icon_button(ui, Icon::ChevronLeft, "Linha anterior", None).clicked() {
                    self.engine.data_prev_row(src);
                }
                let width = ui.available_width() - 36.0;
                match &status {
                    Some(st) => {
                        let (_, picked) = super::rows::row_picker(
                            ui,
                            ("linha-previa", id.raw(), src),
                            &st.records,
                            row,
                            None,
                            width,
                        );
                        if let Some(r) = picked {
                            self.engine.data_select_row(src, r);
                        }
                    }
                    None => {
                        ui.label(RichText::new("sem linhas").monospace());
                    }
                }
                if icon_button(ui, Icon::ChevronRight, "Próxima linha", None).clicked() {
                    self.engine.data_next_row(src);
                }
            });
        }
    }
}
