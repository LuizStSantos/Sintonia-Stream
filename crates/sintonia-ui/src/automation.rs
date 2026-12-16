//! Janela Automação: regras "quando X, faça Y" (horário com fuso, entrada no
//! Output, vídeo que terminou, transmissão/gravação começou ou parou →
//! transmitir, gravar, cortar, overlays, PlayList...). Menu Automação.

use egui::{Align, ComboBox, Layout, RichText, ScrollArea, Ui, vec2};
use sintonia_engine::core::automation::{
    Action, AutomationRule, AutomationSettings, HttpMethod, RecordingOrigin, Step, TakeMode,
    TelaCheiaMostra, TimeTrigger, Trigger, WEEKDAYS,
};
use sintonia_engine::core::vertical::VerticalModel;

use crate::app::SintoniaApp;
use crate::dialogs::unsaved::CloseStep;
use crate::dialogs::{field_label, primary_button, secondary_button, section};
use crate::icons::Icon;
use crate::kit;
use crate::picker::Picker;
use crate::theme::{self, color};
use crate::widgets::{CenteredWindow, VirgulaDecimal};
use crate::widgets::{icon_button, labeled_button};

const LIST_W: f32 = 300.0;

#[derive(Default)]
pub(crate) struct AutomationUi {
    pub(crate) open: bool,
    draft: Option<AutomationSettings>,
    selected: Option<u32>,
    dirty: bool,
    /// Escolha da pasta de "Copiar os arquivos" (regra, ação).
    picker: Picker,
    picking: Option<(u32, usize)>,
    /// Pergunta "Salvar as mudanças?" aberta (X com regras não salvas).
    asking: bool,
}

impl SintoniaApp {
    /// Menu Automação → Regras…
    pub(crate) fn open_automation(&mut self) {
        self.automation.open = true;
        if self.automation.draft.is_none() {
            let draft = self.engine.automation();
            self.automation.selected = draft.rules.first().map(|r| r.id);
            self.automation.draft = Some(draft);
            self.automation.dirty = false;
        }
    }

    fn save_automation(&mut self) {
        let Some(mut draft) = self.automation.draft.clone() else {
            return;
        };
        // A chave geral vale na hora (pode ter mudado pelo menu).
        draft.enabled = self.engine.automation().enabled;
        match self.engine.set_automation(draft) {
            Ok(()) => {
                self.automation.dirty = false;
                self.toasts.info("Regras de automação salvas");
            }
            Err(e) => self.toasts.error(format!("Falha ao salvar: {e}")),
        }
    }

    pub(crate) fn automation_window(&mut self, ctx: &egui::Context) {
        if !self.automation.open {
            return;
        }
        let mut open = true;
        let status = self.engine.automation_status();
        egui::Window::new(
            RichText::new("Automação")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .default_width(1060.0)
        .min_width(900.0)
        .centered(
            ctx,
            egui::Id::unique("janela-automacao"),
            ctx.content_rect().center(),
        )
        .collapsible(false)
        // Só na largura: a altura sai do tamanho da tela (senão a janela crescia).
        .resizable([true, false])
        .open(&mut open)
        .show(ctx, |ui| {
            self.automation_header(ui, &status);
            kit_divider(ui);
            let h = (ctx.content_rect().height() - 330.0).clamp(280.0, 520.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(LIST_W, h), Layout::top_down(Align::Min), |ui| {
                    ui.set_min_height(h);
                    self.automation_list(ui);
                });
                // Linha vertical do tamanho da área (um separator puxaria a janela).
                let (line, _) = ui.allocate_exact_size(vec2(9.0, h), egui::Sense::hover());
                ui.painter().vline(
                    line.center().x,
                    line.y_range(),
                    egui::Stroke::new(1.0, color::border()),
                );
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_height(h);
                        self.automation_editor(ui);
                    },
                );
            });
            kit_divider(ui);
            automation_log(ui, &status);
        });
        let dirty = self.automation.dirty;
        let close = match crate::dialogs::unsaved::close_step(
            ctx,
            "Automação",
            !open,
            dirty,
            &mut self.automation.asking,
        ) {
            CloseStep::Close => true,
            CloseStep::Save => {
                self.save_automation();
                !self.automation.dirty
            }
            CloseStep::Open => false,
        };
        if close {
            self.automation.open = false;
            self.automation.draft = None;
            self.automation.dirty = false;
        }
    }

    fn automation_header(&mut self, ui: &mut Ui, status: &sintonia_engine::AutomationStatus) {
        ui.horizontal(|ui| {
            let on = status.enabled;
            let (text, fill) = if on {
                ("Automação ligada", Some(color::info()))
            } else {
                ("Automação desligada", None)
            };
            if labeled_button(ui, Some(Icon::Clock), text, vec2(190.0, 30.0), fill, true)
                .on_hover_text("Chave geral: desligada, nenhuma regra dispara sozinha")
                .clicked()
                && let Err(e) = self.engine.set_automation_enabled(!on)
            {
                self.toasts.error(format!("Falha ao salvar: {e}"));
            }
            ui.add_space(12.0);
            let line = match (&status.next, on) {
                (_, false) => {
                    "Ligue para as regras dispararem sozinhas. \"Testar agora\" funciona \
                               mesmo desligada."
                        .to_owned()
                }
                (Some((rule, when)), true) => format!("Próximo horário: {rule} — {when}"),
                (None, true) => "Nenhuma regra por horário marcada.".to_owned(),
            };
            ui.add(egui::Label::new(RichText::new(line).color(color::text_dim())).truncate());
            if status.running > 0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    kit::status_pill(
                        ui,
                        &format!("{} RODANDO", status.running),
                        color::info(),
                        false,
                    );
                });
            }
        });
    }

    fn automation_list(&mut self, ui: &mut Ui) {
        section(ui, "REGRAS");
        ui.add_space(4.0);
        let Some(draft) = self.automation.draft.as_mut() else {
            return;
        };
        let mut toggle = None;
        ScrollArea::vertical()
            .id_salt("automacao-regras")
            .max_height(ui.available_height() - 40.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if draft.rules.is_empty() {
                    kit::empty_state(
                        ui,
                        Icon::Clock,
                        "Nenhuma regra",
                        "Ex.: domingo às 18:55 iniciar a transmissão; quando a Câmera 2 entrar \
                         no Output, ligar o título na camada 1.",
                    );
                }
                for rule in &draft.rules {
                    let selected = self.automation.selected == Some(rule.id);
                    let next = match &rule.trigger {
                        Trigger::Horario(t) => t.describe_next_from_now(),
                        _ => None,
                    };
                    let resp = kit::card(selected).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            // Cada regra liga/desliga sozinha (as outras não mudam).
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (text, fill) = if rule.enabled {
                                    ("Ligada", Some(color::preview()))
                                } else {
                                    ("Desligada", None)
                                };
                                if labeled_button(ui, None, text, vec2(82.0, 22.0), fill, true)
                                    .on_hover_text(if rule.enabled {
                                        "Clique para desligar só esta regra"
                                    } else {
                                        "Clique para ligar esta regra"
                                    })
                                    .clicked()
                                {
                                    toggle = Some(rule.id);
                                }
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&rule.name)
                                                .font(theme::forte(13.5))
                                                .color(if rule.enabled {
                                                    color::text()
                                                } else {
                                                    color::text_faint()
                                                }),
                                        )
                                        .truncate(),
                                    );
                                });
                            });
                        });
                        ui.add(
                            egui::Label::new(
                                RichText::new(rule.summary())
                                    .size(11.5)
                                    .color(color::text_dim()),
                            )
                            .wrap(),
                        );
                        if let Some(n) = next.filter(|_| rule.enabled) {
                            ui.label(RichText::new(n).size(11.0).color(color::info()));
                        }
                    });
                    if resp.response.interact(egui::Sense::click()).clicked() {
                        self.automation.selected = Some(rule.id);
                    }
                    ui.add_space(6.0);
                }
            });
        if let Some(id) = toggle
            && let Some(r) = draft.rules.iter_mut().find(|r| r.id == id)
        {
            r.enabled = !r.enabled;
            self.automation.dirty = true;
        }
        ui.add_space(6.0);
        if labeled_button(
            ui,
            Some(Icon::Plus),
            "Nova regra",
            vec2(LIST_W - 8.0, 30.0),
            None,
            true,
        )
        .clicked()
        {
            let id = draft.next_rule_id();
            draft.rules.push(AutomationRule {
                id,
                name: format!("Regra {id}"),
                ..AutomationRule::default()
            });
            self.automation.selected = Some(id);
            self.automation.dirty = true;
        }
    }

    fn automation_editor(&mut self, ui: &mut Ui) {
        let inputs: Vec<String> = self
            .snapshot
            .inputs
            .iter()
            .map(|i| i.title.clone())
            .collect();
        let playlists = self.engine.playlist().lists;
        let destinations = self.engine.stream_destination_labels();
        let outputs = self.engine.external_output_names();
        let selected = self.automation.selected;
        let was_dirty = self.automation.dirty;
        let mut delete = false;
        let mut test = None;
        let mut save = false;
        let mut undo = false;
        let mut changed = false;
        {
            let ui_state = &mut self.automation;
            let Some(draft) = ui_state.draft.as_mut() else {
                return;
            };
            // Pasta escolhida na janela do sistema.
            if let Some(dir) = ui_state.picker.take().and_then(|d| d.into_iter().next())
                && let Some((rule_id, step)) = ui_state.picking.take()
                && let Some(Action::CopiarArquivos { pasta }) = draft
                    .rules
                    .iter_mut()
                    .find(|r| r.id == rule_id)
                    .and_then(|r| r.steps.get_mut(step))
                    .map(|s| &mut s.action)
            {
                *pasta = dir.display().to_string();
                ui_state.dirty = true;
            }
            let picker = &mut ui_state.picker;
            let picking = &mut ui_state.picking;
            let Some(rule) = selected.and_then(|id| draft.rules.iter_mut().find(|r| r.id == id))
            else {
                ui.add_space(20.0);
                ui.label(
                    RichText::new("Escolha uma regra à esquerda ou crie uma nova.")
                        .color(color::text_dim()),
                );
                return;
            };
            let before = rule.clone();
            ScrollArea::vertical()
                .id_salt("automacao-editor")
                .max_height(ui.available_height() - 44.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        field_label(ui, "Nome");
                        ui.add(
                            egui::TextEdit::singleline(&mut rule.name)
                                .desired_width(320.0)
                                .char_limit(80),
                        );
                        ui.add_space(12.0);
                        crate::widgets::checkbox(ui, &mut rule.enabled, "Regra ligada")
                            .on_hover_text(
                                "Desligue só esta regra; as outras continuam funcionando",
                            );
                    });
                    ui.add_space(10.0);
                    section(ui, "QUANDO");
                    ui.add_space(4.0);
                    trigger_editor(ui, &mut rule.trigger, &inputs, rule.id);
                    ui.add_space(12.0);
                    section(ui, "FAÇA (EM ORDEM)");
                    ui.add_space(4.0);
                    let lists = Lists {
                        inputs: &inputs,
                        playlists: &playlists,
                        destinations: &destinations,
                        outputs: &outputs,
                    };
                    let mut folder = FolderPick {
                        picker: &mut *picker,
                        picking: &mut *picking,
                        rule: rule.id,
                    };
                    steps_editor(ui, &mut rule.steps, &lists, &mut folder);
                });
            if *rule != before {
                changed = true;
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if labeled_button(
                    ui,
                    Some(Icon::Play),
                    "Testar agora",
                    vec2(140.0, 30.0),
                    None,
                    true,
                )
                .on_hover_text("Salva e executa as ações desta regra agora (mesmo desligada)")
                .clicked()
                {
                    test = Some(rule.id);
                }
                if labeled_button(
                    ui,
                    Some(Icon::Trash),
                    "Excluir regra",
                    vec2(140.0, 30.0),
                    None,
                    true,
                )
                .clicked()
                {
                    delete = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if was_dirty || ui_state.dirty || changed {
                        "Salvar"
                    } else {
                        "Salvo"
                    };
                    if primary_button(ui, label).clicked() {
                        save = true;
                    }
                    if secondary_button(ui, "Desfazer").clicked() {
                        undo = true;
                    }
                });
            });
        }
        if changed {
            self.automation.dirty = true;
        }
        if undo {
            self.automation.draft = Some(self.engine.automation());
            self.automation.dirty = false;
            return;
        }
        if delete && let (Some(draft), Some(id)) = (self.automation.draft.as_mut(), selected) {
            draft.rules.retain(|r| r.id != id);
            self.automation.selected = draft.rules.first().map(|r| r.id);
            self.automation.dirty = true;
        }
        if let Some(id) = test {
            self.save_automation();
            if let Err(e) = self.engine.run_rule_now(id) {
                self.toasts.error(format!("Testar: {e}"));
            }
        }
        if save {
            self.save_automation();
        }
    }

    /// Indicador "AUTO" no alto (com o próximo horário na dica).
    pub(crate) fn automation_indicator(&mut self, ui: &mut Ui, label: bool) {
        let status = self.engine.automation_status();
        if !status.enabled {
            return;
        }
        let tip = match &status.next {
            Some((rule, when)) => format!("Automação ligada\nPróximo: {rule} — {when}"),
            None => "Automação ligada".to_owned(),
        };
        let light = if status.running > 0 {
            color::info()
        } else {
            color::info().gamma_multiply(0.6)
        };
        let text = if label { "AUTO" } else { "" };
        if crate::widgets::indicator(ui, text, light, color::text())
            .on_hover_text(tip)
            .interact(egui::Sense::click())
            .clicked()
        {
            self.open_automation();
        }
        ui.add_space(10.0);
    }
}

fn kit_divider(ui: &mut Ui) {
    ui.add_space(6.0);
    ui.add(egui::Separator::default().spacing(0.0));
    ui.add_space(6.0);
}

/// Combo de entradas (pelo nome). Mantém um nome que não existe mais, marcado.
fn input_combo(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    value: &mut String,
    inputs: &[String],
) {
    let missing = !value.is_empty() && !inputs.iter().any(|i| i == value);
    let text = if value.is_empty() {
        RichText::new("escolha a entrada").color(color::text_faint())
    } else if missing {
        RichText::new(format!("{value} (não está aberta)")).color(color::warning())
    } else {
        RichText::new(value.as_str())
    };
    ComboBox::from_id_salt(id)
        .width(240.0)
        .selected_text(text)
        .show_ui(ui, |ui| {
            for name in inputs {
                ui.selectable_value(value, name.clone(), name);
            }
        });
}

fn trigger_editor(ui: &mut Ui, trigger: &mut Trigger, inputs: &[String], rule_id: u32) {
    let mut kind = trigger.kind_index();
    ui.horizontal(|ui| {
        ComboBox::from_id_salt(("gatilho", rule_id))
            .width(240.0)
            .selected_text(Trigger::KINDS[kind])
            .show_ui(ui, |ui| {
                for (i, label) in Trigger::KINDS.iter().enumerate() {
                    ui.selectable_value(&mut kind, i, *label);
                }
            });
        if let Some(input) = trigger_input_mut(trigger) {
            input_combo(ui, ("gatilho-entrada", rule_id), input, inputs);
        }
        if let Trigger::GravacaoTerminou { origem } = trigger {
            ComboBox::from_id_salt(("gatilho-origem", rule_id))
                .width(200.0)
                .selected_text(origem.label())
                .show_ui(ui, |ui| {
                    for o in RecordingOrigin::ALL {
                        ui.selectable_value(origem, o, o.label());
                    }
                });
        }
    });
    if matches!(trigger, Trigger::GravacaoTerminou { .. }) {
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Dispara quando os arquivos terminam de ser fechados no disco (alguns \
                 segundos depois de parar). Gravação em partes e MultiCorder: todos os \
                 arquivos juntos.",
            )
            .color(color::text_dim()),
        );
    }
    if kind != trigger.kind_index() {
        *trigger = trigger.with_kind(kind);
    }
    if let Trigger::Horario(t) = trigger {
        ui.add_space(6.0);
        time_editor(ui, t, rule_id);
        ui.add_space(4.0);
        match (t.problem(), t.describe_next_from_now()) {
            (Some(p), _) => {
                ui.label(RichText::new(p).color(color::warning()));
            }
            (None, Some(n)) => {
                ui.label(RichText::new(format!("Próximo: {n}")).color(color::info()))
                    .on_hover_text("Data e hora no relógio deste computador");
            }
            (None, None) => {
                ui.label(
                    RichText::new("Essa data já passou: a regra não dispara mais.")
                        .color(color::warning()),
                );
            }
        }
    }
}

fn trigger_input_mut(trigger: &mut Trigger) -> Option<&mut String> {
    match trigger {
        Trigger::EntrouNoAr { input }
        | Trigger::SaiuDoAr { input }
        | Trigger::VideoTerminou { input } => Some(input),
        _ => None,
    }
}

fn time_editor(ui: &mut Ui, t: &mut TimeTrigger, rule_id: u32) {
    egui::Grid::new(("horario", rule_id))
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            field_label(ui, "Hora");
            ui.add(
                egui::TextEdit::singleline(&mut t.time)
                    .desired_width(90.0)
                    .char_limit(8)
                    .hint_text("19:00"),
            );
            ui.end_row();

            field_label(ui, "Fuso");
            crate::widgets::timezone_picker(ui, ("fuso", rule_id), &mut t.timezone);
            ui.end_row();

            field_label(ui, "Dias");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let single = t.date.as_deref().is_some_and(|d| !d.trim().is_empty());
                for (i, name) in WEEKDAYS.iter().enumerate() {
                    let on = t.days[i];
                    if labeled_button(
                        ui,
                        None,
                        name,
                        vec2(44.0, 26.0),
                        on.then(color::info),
                        !single,
                    )
                    .clicked()
                    {
                        t.days[i] = !on;
                    }
                }
                ui.add_space(6.0);
                if ui.small_button("Todo dia").clicked() {
                    t.days = [true; 7];
                }
                if ui.small_button("Seg a Sex").clicked() {
                    t.days = [true, true, true, true, true, false, false];
                }
            });
            ui.end_row();

            field_label(ui, "Só no dia");
            ui.horizontal(|ui| {
                let mut date = t.date.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut date)
                            .desired_width(110.0)
                            .char_limit(10)
                            .hint_text("DD/MM/AAAA"),
                    )
                    .changed()
                {
                    t.date = (!date.trim().is_empty()).then_some(date);
                }
                ui.label(
                    RichText::new("vazio = repete nos dias marcados")
                        .size(11.5)
                        .color(color::text_faint()),
                );
            });
            ui.end_row();
        });
}

/// Nomes que aparecem nas listas das ações.
struct Lists<'a> {
    inputs: &'a [String],
    playlists: &'a [String],
    destinations: &'a [String],
    /// Saídas da Externa (NDI/SDI), pelo nome.
    outputs: &'a [String],
}

/// Janela "Procurar…" da pasta de "Copiar os arquivos".
struct FolderPick<'a> {
    picker: &'a mut Picker,
    picking: &'a mut Option<(u32, usize)>,
    rule: u32,
}

fn steps_editor(
    ui: &mut Ui,
    steps: &mut Vec<Step>,
    lists: &Lists<'_>,
    folder: &mut FolderPick<'_>,
) {
    let n = steps.len();
    let mut remove = None;
    let mut swap = None;
    for (i, step) in steps.iter_mut().enumerate() {
        kit::card(false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::hover());
                kit::number_badge(
                    ui.painter(),
                    r.center(),
                    i + 1,
                    color::panel_2(),
                    color::text(),
                );
                ui.label(RichText::new("Esperar").color(color::text_dim()));
                ui.add(
                    egui::DragValue::new(&mut step.delay_secs)
                        .range(0.0..=86_400.0)
                        .speed(0.1)
                        .max_decimals(1)
                        .virgula()
                        .suffix(" s"),
                )
                .on_hover_text("Espera antes desta ação (depois da anterior)");
                let mut kind = step.action.kind_index();
                ComboBox::from_id_salt(("acao", i))
                    .width(220.0)
                    .selected_text(Action::KINDS[kind])
                    .show_ui(ui, |ui| {
                        for (k, label) in Action::KINDS.iter().enumerate() {
                            ui.selectable_value(&mut kind, k, *label);
                        }
                    });
                if kind != step.action.kind_index() {
                    step.action = step.action.with_kind(kind);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Trash, "Tirar esta ação", None).clicked() {
                        remove = Some(i);
                    }
                    if i + 1 < n && icon_button(ui, Icon::ChevronDown, "Descer", None).clicked() {
                        swap = Some((i, i + 1));
                    }
                    if i > 0 && icon_button(ui, Icon::ChevronUp, "Subir", None).clicked() {
                        swap = Some((i - 1, i));
                    }
                });
            });
            action_params(ui, &mut step.action, lists, folder, i);
        });
        ui.add_space(6.0);
    }
    if let Some(i) = remove {
        steps.remove(i);
    }
    if let Some((a, b)) = swap {
        steps.swap(a, b);
    }
    if labeled_button(
        ui,
        Some(Icon::Plus),
        "Adicionar ação",
        vec2(170.0, 28.0),
        None,
        true,
    )
    .clicked()
    {
        steps.push(Step::default());
    }
}

fn action_params(
    ui: &mut Ui,
    action: &mut Action,
    lists: &Lists<'_>,
    folder: &mut FolderPick<'_>,
    i: usize,
) {
    let Lists {
        inputs,
        playlists,
        destinations,
        outputs,
    } = *lists;
    let needs = action.input().is_some()
        || action.channel().is_some()
        || action.playlist().is_some()
        || action.destination().is_some()
        || action.external_output().is_some()
        || matches!(
            action,
            Action::CopiarArquivos { .. }
                | Action::VerticalModelo { .. }
                | Action::TelaCheia { .. }
                | Action::ChamarApi { .. }
        );
    let action_kind = action.kind_index();
    if !needs {
        return;
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| match action {
        Action::OverlayLigar { channel, input } => {
            field_label(ui, "Camada");
            channel_buttons(ui, channel);
            ui.add_space(8.0);
            field_label(ui, "Entrada");
            input_combo(ui, ("acao-entrada", i), input, inputs);
        }
        Action::OverlayDesligar { channel } => {
            field_label(ui, "Camada");
            channel_buttons(ui, channel);
        }
        Action::Output { input, mode } | Action::TocarNoOutput { input, mode } => {
            field_label(ui, "Entrada");
            input_combo(ui, ("acao-entrada", i), input, inputs);
            ui.add_space(8.0);
            field_label(ui, "Como");
            let label = |m: TakeMode| match m {
                TakeMode::Corte => "Corte".to_owned(),
                TakeMode::QuickPlay => "Quick Play".to_owned(),
                TakeMode::Botao(n) => format!("Transição {n}"),
            };
            ComboBox::from_id_salt(("acao-modo", i))
                .width(130.0)
                .selected_text(label(*mode))
                .show_ui(ui, |ui| {
                    for m in [
                        TakeMode::Corte,
                        TakeMode::QuickPlay,
                        TakeMode::Botao(1),
                        TakeMode::Botao(2),
                        TakeMode::Botao(3),
                        TakeMode::Botao(4),
                    ] {
                        ui.selectable_value(mode, m, label(m));
                    }
                });
        }
        Action::IniciarTransmissao { destination } | Action::PararTransmissao { destination } => {
            field_label(ui, "Destino");
            let missing = !destination.is_empty() && !destinations.iter().any(|d| d == destination);
            let text = if destination.is_empty() {
                RichText::new("todos os habilitados")
            } else if missing {
                RichText::new(format!("{destination} (não existe)")).color(color::warning())
            } else {
                RichText::new(destination.as_str())
            };
            ComboBox::from_id_salt(("acao-destino", i))
                .width(240.0)
                .selected_text(text)
                .show_ui(ui, |ui| {
                    ui.selectable_value(destination, String::new(), "todos os habilitados");
                    for d in destinations {
                        ui.selectable_value(destination, d.clone(), d);
                    }
                });
        }
        Action::IniciarExterna { saida } | Action::PararExterna { saida } => {
            // Ligar: vazio = as marcadas; desligar: vazio = todas.
            let all = if matches!(action_kind, 6) {
                "as marcadas (botão Externa)"
            } else {
                "todas"
            };
            field_label(ui, "Saída");
            let missing = !saida.is_empty()
                && !outputs
                    .iter()
                    .any(|o| o.to_lowercase() == saida.to_lowercase());
            let text = if saida.is_empty() {
                RichText::new(all)
            } else if missing {
                RichText::new(format!("{saida} (não existe)")).color(color::warning())
            } else {
                RichText::new(saida.as_str())
            };
            ComboBox::from_id_salt(("acao-saida-externa", i))
                .width(240.0)
                .selected_text(text)
                .show_ui(ui, |ui| {
                    ui.selectable_value(saida, String::new(), all);
                    for o in outputs {
                        ui.selectable_value(saida, o.clone(), o);
                    }
                });
        }
        Action::PlayListIniciar { name } | Action::PlayListEscolher { name } => {
            // "Iniciar" aceita "a escolhida"; "Deixar pronta" precisa de um nome.
            let any = matches!(action_kind, 16);
            field_label(ui, "PlayList");
            let missing = !name.is_empty() && !playlists.iter().any(|p| p == name);
            let text = if name.is_empty() {
                if any {
                    RichText::new("a que estiver escolhida")
                } else {
                    RichText::new("escolha a PlayList").color(color::text_faint())
                }
            } else if missing {
                RichText::new(format!("{name} (não existe)")).color(color::warning())
            } else {
                RichText::new(name.as_str())
            };
            ComboBox::from_id_salt(("acao-playlist", i))
                .width(240.0)
                .selected_text(text)
                .show_ui(ui, |ui| {
                    if any {
                        ui.selectable_value(name, String::new(), "a que estiver escolhida");
                    }
                    for p in playlists {
                        ui.selectable_value(name, p.clone(), p);
                    }
                });
        }
        Action::Preview { input }
        | Action::Play { input }
        | Action::Pausar { input }
        | Action::VoltarAoInicio { input } => {
            field_label(ui, "Entrada");
            input_combo(ui, ("acao-entrada", i), input, inputs);
        }
        Action::TelaCheia { mostrar, input } => {
            field_label(ui, "Mostrar");
            ComboBox::from_id_salt(("acao-tela-cheia", i))
                .width(180.0)
                .selected_text(mostrar.label())
                .show_ui(ui, |ui| {
                    for m in TelaCheiaMostra::ALL {
                        ui.selectable_value(mostrar, m, m.label());
                    }
                });
            if *mostrar == TelaCheiaMostra::Entrada {
                ui.add_space(8.0);
                field_label(ui, "Entrada");
                input_combo(ui, ("acao-entrada", i), input, inputs);
            } else {
                ui.label(
                    RichText::new(if *mostrar == TelaCheiaMostra::Fechar {
                        "fecha a janela da tela cheia"
                    } else {
                        "abre no monitor escolhido no botão Tela cheia"
                    })
                    .size(12.0)
                    .color(color::text_dim()),
                );
            }
        }
        Action::VerticalModelo { modelo } => {
            field_label(ui, "Modelo");
            ComboBox::from_id_salt(("acao-vertical", i))
                .width(200.0)
                .selected_text(modelo.label())
                .show_ui(ui, |ui| {
                    for m in VerticalModel::ALL {
                        ui.selectable_value(modelo, m, m.label());
                    }
                });
            ui.label(
                RichText::new("vale na hora, mesmo no ar")
                    .size(12.0)
                    .color(color::text_dim()),
            );
        }
        Action::ChamarApi { metodo, url, .. } => {
            field_label(ui, "Endereço");
            ComboBox::from_id_salt(("acao-metodo", i))
                .width(86.0)
                .selected_text(metodo.label())
                .show_ui(ui, |ui| {
                    for m in HttpMethod::ALL {
                        ui.selectable_value(metodo, m, m.label());
                    }
                });
            ui.add(
                egui::TextEdit::singleline(url)
                    .desired_width(380.0)
                    .hint_text("http://192.168.1.22:8787/live/1/end"),
            );
        }
        Action::CopiarArquivos { pasta } => {
            field_label(ui, "Pasta");
            ui.add(
                egui::TextEdit::singleline(pasta)
                    .desired_width(320.0)
                    .hint_text(r"D:\Cópias  ou  \\servidor\videos"),
            );
            let waiting = *folder.picking == Some((folder.rule, i)) && folder.picker.busy();
            if ui
                .add_enabled(
                    !folder.picker.busy(),
                    egui::Button::new(if waiting {
                        "Escolhendo…"
                    } else {
                        "Procurar…"
                    })
                    .min_size(vec2(90.0, 26.0)),
                )
                .clicked()
            {
                let start = std::path::PathBuf::from(pasta.trim());
                folder
                    .picker
                    .pick_folder(ui.ctx(), "Copiar as gravações para", &start);
                *folder.picking = Some((folder.rule, i));
            }
        }
        _ => {}
    });
    if let Action::ChamarApi {
        metodo,
        cabecalho,
        valor,
        corpo,
        ..
    } = action
    {
        api_fields(ui, *metodo, cabecalho, valor, corpo, i);
    }
    if matches!(action, Action::CopiarArquivos { .. }) {
        ui.add_space(4.0);
        // Cada sistema chega no servidor de um jeito.
        let network = if cfg!(target_os = "windows") {
            "Servidor/NAS: use o caminho da rede (\\\\servidor\\pasta) que abre no \
             Explorador de Arquivos."
        } else if cfg!(target_os = "macos") {
            "Servidor/NAS: conecte no Finder (Ir → Conectar ao Servidor) e escolha a \
             pasta em /Volumes."
        } else {
            "Servidor/NAS: monte a pasta da rede no sistema (ex.: /mnt/servidor) e \
             escolha-a aqui."
        };
        ui.label(
            RichText::new(format!(
                "{network} O original fica onde está; a cópia aparece com o nome completo \
                 só quando termina."
            ))
            .color(color::text_dim()),
        );
    }
}

/// Resto da ação "Chamar API": cabeçalho com a chave escondida, corpo (POST e
/// PUT) e a explicação.
fn api_fields(
    ui: &mut Ui,
    method: HttpMethod,
    header: &mut String,
    value: &mut String,
    body: &mut String,
    i: usize,
) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        field_label(ui, "Cabeçalho");
        ui.add(
            egui::TextEdit::singleline(header)
                .desired_width(130.0)
                .hint_text("X-Live-Key"),
        );
        ui.add_space(6.0);
        field_label(ui, "Valor");
        // A chave fica escondida como a da transmissão; o olho mostra.
        let id = ui.make_persistent_id(("acao-api-mostrar", i));
        let show = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(200.0)
                .password(!show)
                .hint_text("a chave (opcional)"),
        );
        let tip = if show {
            "Esconder o valor"
        } else {
            "Mostrar o valor"
        };
        if icon_button(ui, Icon::Eye, tip, show.then(color::info)).clicked() {
            ui.data_mut(|d| d.insert_temp(id, !show));
        }
    });
    if method.has_body() {
        ui.add_space(4.0);
        ui.horizontal_top(|ui| {
            field_label(ui, "Corpo");
            ui.add(
                egui::TextEdit::multiline(body)
                    .desired_rows(2)
                    .desired_width(420.0)
                    .font(egui::TextStyle::Monospace)
                    .hint_text(r#"{"minutes": 30}   (vazio = sem corpo)"#),
            );
        });
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new(
            "Chama o endereço de outro programa (encoder, playout, Companion…), na hora da \
             regra, sem travar a tela. A chave no cabeçalho fica escondida aqui e nem ela nem \
             o ?… do endereço vão para o registro; a resposta (ex.: 200 OK, 409) aparece \
             no registro abaixo. Espera até 10 s.",
        )
        .color(color::text_dim()),
    );
}

fn channel_buttons(ui: &mut Ui, channel: &mut u8) {
    ui.spacing_mut().item_spacing.x = 4.0;
    for n in 1..=4u8 {
        if labeled_button(
            ui,
            None,
            &n.to_string(),
            vec2(30.0, 26.0),
            (*channel == n).then(color::info),
            true,
        )
        .clicked()
        {
            *channel = n;
        }
    }
}

fn automation_log(ui: &mut Ui, status: &sintonia_engine::AutomationStatus) {
    section(ui, "REGISTRO (MAIS RECENTES PRIMEIRO)");
    ui.add_space(4.0);
    ScrollArea::vertical()
        .id_salt("automacao-registro")
        .max_height(110.0)
        .min_scrolled_height(110.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if status.log.is_empty() {
                ui.label(RichText::new("Nada disparou ainda.").color(color::text_faint()));
            }
            for entry in &status.log {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&entry.time)
                            .monospace()
                            .size(11.5)
                            .color(color::text_faint()),
                    );
                    ui.label(
                        RichText::new(&entry.rule)
                            .size(12.0)
                            .strong()
                            .color(color::text_dim()),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(&entry.text).size(12.0).color(
                            if entry.ok {
                                color::text()
                            } else {
                                color::warning()
                            },
                        ))
                        .truncate(),
                    );
                });
            }
        });
}
