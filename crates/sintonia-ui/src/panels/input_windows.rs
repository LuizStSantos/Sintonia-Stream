//! Janelas de cada entrada: propriedades (engrenagem) e monitor (tela própria).

use egui::{ComboBox, RichText, Sense, vec2};
use sintonia_engine::core::InputId;
use sintonia_engine::core::state::{InputInfo, InputKind};

use crate::app::SintoniaApp;
use crate::dialogs::field_label;
use crate::theme::{self, color};
use crate::widgets::{
    VirgulaDecimal, checkbox, labeled_button, paint_frame, radio_value, timeline_bar,
};

impl SintoniaApp {
    /// Entradas que podem dar o som para `info`: qualquer uma com som —
    /// microfone, placa de captura, câmera, NDI, VT —, as ao vivo mesmo antes
    /// de o som chegar. Títulos não entram (não têm som próprio).
    pub(crate) fn audio_candidates(&self, info: &InputInfo) -> Vec<(InputId, String)> {
        self.snapshot
            .inputs
            .iter()
            .filter(|o| {
                o.id != info.id
                    && o.kind != InputKind::Title
                    && (o.has_audio || o.audio_from.is_some() || o.kind.is_live())
            })
            .map(|o| {
                let quiet = if o.has_audio || o.audio_from.is_some() {
                    ""
                } else {
                    " (sem som agora)"
                };
                (o.id, format!("{} · {}{quiet}", o.number, o.title))
            })
            .collect()
    }

    /// Som de um título (modelo do Composer): nenhum, o das entradas que
    /// aparecem nas camadas Entrada do modelo, ou o de qualquer outra entrada
    /// (câmera, placa, NDI, microfone). O som sai no canal da própria entrada,
    /// enquanto o título estiver no ar.
    fn title_audio(&mut self, ui: &mut egui::Ui, info: &InputInfo) {
        #[derive(Clone, Copy, PartialEq)]
        enum Som {
            Nenhum,
            Camadas,
            De(InputId),
        }
        let id = info.id;
        let current = match (info.layers_audio, info.audio_from) {
            (true, _) => Som::Camadas,
            (false, Some(from)) => Som::De(from),
            (false, None) => Som::Nenhum,
        };
        let candidates = self.audio_candidates(info);
        let label = |som: Som| match som {
            Som::Nenhum => "Sem som".to_owned(),
            Som::Camadas => "Das entradas do modelo (camadas Entrada)".to_owned(),
            Som::De(from) => candidates.iter().find(|(i, _)| *i == from).map_or_else(
                || "Outra entrada".to_owned(),
                |(_, t)| format!("Entrada {t}"),
            ),
        };
        field_label(ui, "Som desta entrada");
        let mut chosen = current;
        ComboBox::from_id_salt(("som-titulo", id.raw()))
            .width(ui.available_width())
            .selected_text(label(current))
            .show_ui(ui, |ui| {
                for som in [Som::Nenhum, Som::Camadas]
                    .into_iter()
                    .chain(candidates.iter().map(|(i, _)| Som::De(*i)))
                {
                    ui.selectable_value(&mut chosen, som, label(som));
                }
            });
        if chosen != current {
            let result = match chosen {
                Som::Nenhum => self
                    .engine
                    .set_layers_audio(id, false)
                    .and_then(|()| self.engine.set_audio_source(id, None)),
                Som::Camadas => self.engine.set_layers_audio(id, true),
                Som::De(from) => self.engine.set_audio_source(id, Some(from)),
            };
            if let Err(e) = result {
                self.toasts.error(format!("Som do título: {e}"));
            }
        }
        let hint = match chosen {
            Som::Nenhum => "Só imagem: o título entra no ar sem mexer no som.",
            Som::Camadas => {
                "Com o título no ar, o som das câmeras e VTs das camadas Entrada vai \
                 junto (volume e mudo de cada uma, no mixer)."
            }
            Som::De(_) => {
                "Com o título no ar, o som dessa entrada vai junto (volume e mudo \
                 dela, no mixer). Ela passa a seguir o vídeo: soa quando ela ou o \
                 título estão no ar."
            }
        };
        ui.label(RichText::new(hint).color(color::text_dim()).size(11.5));
        if let Som::De(from) = chosen
            && let Some(n) = self
                .snapshot
                .inputs
                .iter()
                .find(|i| i.id == from)
                .map(|i| i.number)
        {
            ui.add_space(4.0);
            if ui.button(format!("Abrir a entrada {n}")).clicked() {
                self.props_switch = Some(from);
            }
        }
    }

    /// "1, 3 e 4": números das entradas, para textos.
    pub(crate) fn input_numbers(&self, ids: &[InputId]) -> String {
        let numbers: Vec<String> = ids
            .iter()
            .filter_map(|id| self.snapshot.inputs.iter().find(|i| i.id == *id))
            .map(|i| i.number.to_string())
            .collect();
        match numbers.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} e {last}", rest.join(", ")),
            Some((last, _)) => last.clone(),
            None => String::new(),
        }
    }

    /// Categoria da entrada: "Nenhuma" e as 6 cores (como no vMix).
    fn category_picker(&self, ui: &mut egui::Ui, info: &InputInfo) {
        use sintonia_engine::core::category::CATEGORY_COUNT;
        field_label(ui, "Categoria");
        let names = self.engine.categories();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let size = vec2(28.0, 24.0);
            let none = info.category.is_none();
            let (r, resp) = ui.allocate_exact_size(size, Sense::click());
            ui.painter().rect_stroke(
                r,
                egui::CornerRadius::same(4),
                egui::Stroke::new(
                    if none { 2.0 } else { 1.0 },
                    if none { color::text() } else { color::border() },
                ),
                egui::StrokeKind::Inside,
            );
            ui.painter().line_segment(
                [
                    r.left_bottom() + vec2(7.0, -6.0),
                    r.right_top() + vec2(-7.0, 6.0),
                ],
                egui::Stroke::new(1.5, color::text_faint()),
            );
            if resp.on_hover_text("Nenhuma").clicked() {
                self.engine.set_input_category(info.id, None);
            }
            for c in 0..CATEGORY_COUNT {
                let chosen = info.category == Some(c as u8);
                let (r, resp) = ui.allocate_exact_size(size, Sense::click());
                let fill = color::category(c);
                ui.painter().rect_filled(
                    r,
                    egui::CornerRadius::same(4),
                    if chosen || resp.hovered() {
                        fill
                    } else {
                        fill.gamma_multiply(0.6)
                    },
                );
                if chosen {
                    ui.painter().rect_stroke(
                        r,
                        egui::CornerRadius::same(4),
                        egui::Stroke::new(2.0, color::text()),
                        egui::StrokeKind::Inside,
                    );
                }
                if resp.on_hover_text(names.label(c)).clicked() {
                    self.engine.set_input_category(info.id, Some(c as u8));
                }
            }
        });
        if let Some(c) = info.category {
            ui.label(
                RichText::new(names.label(usize::from(c)))
                    .size(11.5)
                    .color(color::text_dim()),
            );
        }
    }

    /// Mark In / Mark Out (como no vMix): o trecho do vídeo que toca. Marca na
    /// posição atual; a linha do tempo mostra a entrada (verde) e a saída
    /// (vermelha).
    fn marks_editor(&self, ui: &mut egui::Ui, info: &InputInfo) {
        let id = info.id;
        ui.add_space(6.0);
        field_label(ui, "Trecho que toca (Mark In / Mark Out)");
        if let Some(to) = timeline_bar(
            ui,
            ("trecho", id.raw()),
            info.position,
            info.duration,
            (info.mark_in, info.mark_out),
            vec2(ui.available_width(), 22.0),
        ) {
            let _ = self.engine.seek(id, to);
        }
        ui.add_space(4.0);
        let has_marks = info.mark_in.is_some() || info.mark_out.is_some();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let w = ((ui.available_width() - 12.0) / 3.0).max(60.0);
            let size = vec2(w, 26.0);
            let here = info.position;
            if labeled_button(ui, None, "Mark In", size, None, here.is_some())
                .on_hover_text("O vídeo passa a começar aqui (e o loop volta para cá)")
                .clicked()
            {
                let _ = self.engine.set_marks(id, here, info.mark_out);
            }
            if labeled_button(ui, None, "Mark Out", size, None, here.is_some())
                .on_hover_text("O vídeo passa a terminar aqui")
                .clicked()
            {
                let _ = self.engine.set_marks(id, info.mark_in, here);
            }
            if labeled_button(ui, None, "Limpar", size, None, has_marks)
                .on_hover_text("Tocar o arquivo inteiro de novo")
                .clicked()
            {
                let _ = self.engine.set_marks(id, None, None);
            }
        });
        // Conferir os pontos: "Ver entrada" para no começo do trecho; "Ver
        // saída" toca os últimos 3 segundos até o Mark Out.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let w = ((ui.available_width() - 6.0) / 2.0).max(80.0);
            let size = vec2(w, 26.0);
            let start = info.play_start();
            if labeled_button(ui, None, "Ver entrada", size, None, info.duration.is_some())
                .on_hover_text("Vai para o Mark In (ou o começo) e pausa ali")
                .clicked()
            {
                let _ = self.engine.pause(id);
                let _ = self.engine.seek(id, start);
            }
            let end = info.play_end();
            if labeled_button(ui, None, "Ver saída", size, None, end.is_some())
                .on_hover_text("Toca os 3 segundos antes do Mark Out (ou do fim)")
                .clicked()
                && let Some(end) = end
            {
                let from = end
                    .saturating_sub(std::time::Duration::from_secs(3))
                    .max(start);
                let _ = self.engine.seek(id, from);
                let _ = self.engine.play(id);
            }
        });
        let fmt = |d: Option<std::time::Duration>| {
            d.map_or_else(
                || "—".to_owned(),
                sintonia_engine::core::time::format_hms_cs,
            )
        };
        let text = if has_marks {
            format!(
                "Entra {}  ·  Sai {}  ·  Trecho {}",
                fmt(Some(info.play_start())),
                fmt(info.play_end()),
                fmt(info.play_length())
            )
        } else {
            "Sem marcas: toca o arquivo inteiro.".to_owned()
        };
        ui.add_space(2.0);
        ui.label(RichText::new(text).size(11.5).color(color::text_dim()));
    }

    pub(crate) fn input_windows(&mut self, ctx: &egui::Context) {
        self.input_props_window(ctx);
        self.input_monitor_windows(ctx);
    }

    fn input_props_window(&mut self, ctx: &egui::Context) {
        let Some((id, mut name)) = self.input_props.take() else {
            return;
        };
        let Some(info) = self.snapshot.inputs.iter().find(|i| i.id == id).cloned() else {
            return;
        };
        // A janela grande (Geral, Áudio e, com imagem, Cor, Chroma key e
        // Posição) para todas: vídeo, câmera, som e título.
        if self.input_settings_window(ctx, &info, &mut name) {
            self.input_props = Some((id, name));
        } else {
            self.look_eyedropper = false;
        }
        // "Abrir a entrada N" (a que dá o som desta): troca de janela.
        if let Some(next) = self.props_switch.take()
            && let Some(other) = self.snapshot.inputs.iter().find(|i| i.id == next)
        {
            self.input_props = Some((next, other.title.clone()));
            self.input_props_tab = crate::panels::input_look::PropsTab::Audio;
            self.look_eyedropper = false;
        }
    }

    /// Aba Geral: nome, categoria, loop e Mark In/Out (título: Editor de
    /// título e o modelo no Composer). Devolve `true` para fechar a janela
    /// (abriu outra no lugar).
    pub(crate) fn general_tab(
        &mut self,
        ui: &mut egui::Ui,
        info: &InputInfo,
        name: &mut String,
    ) -> bool {
        let id = info.id;
        let mut close = false;
        if info.kind == InputKind::Title {
            let full = vec2(ui.available_width(), 28.0);
            if ui
                .add(egui::Button::new("Editor de título…").min_size(full))
                .on_hover_text("Os textos do título e as fontes de dados.")
                .clicked()
            {
                self.open_title_editor(id);
                close = true;
            }
            if ui
                .add(egui::Button::new("Abrir o modelo no Composer").min_size(full))
                .on_hover_text("Posição, cores, camadas e animação do modelo deste título.")
                .clicked()
            {
                let model = self.engine.title_fields(id).map(|f| f.model_id);
                self.open_composer(model);
                close = true;
            }
            ui.add_space(4.0);
        }
        if info.kind == InputKind::Browser {
            let full = vec2(ui.available_width(), 28.0);
            if ui
                .add(egui::Button::new("Interagir…").min_size(full))
                .on_hover_text("Clicar, digitar, fazer login ou trocar de página.")
                .clicked()
            {
                self.open_browser_window(id);
                close = true;
            }
            ui.add_space(4.0);
        }
        field_label(ui, "Nome");
        let edit = ui.add(
            egui::TextEdit::singleline(name)
                .desired_width(f32::INFINITY)
                .char_limit(80),
        );
        if edit.changed() && !name.trim().is_empty() {
            let _ = self.engine.rename_input(id, name);
        }
        self.category_picker(ui, info);
        self.click_section(ui, info);
        self.signal_section(ui, info);
        if info.kind.has_timeline() {
            let mut looping = info.looping;
            if checkbox(ui, &mut looping, "Repetir (loop)").changed() {
                let _ = self.engine.set_looping(id, looping);
            }
            self.marks_editor(ui, info);
        }
        close
    }

    /// "Ao clicar na caixa", como no vMix: pôr no Preview (padrão) ou levar
    /// direto ao Output com Cut, Quick Play ou um efeito próprio.
    fn click_section(&self, ui: &mut egui::Ui, info: &InputInfo) {
        use sintonia_engine::core::transition::{ClickAction, TransitionConfig, TransitionKind};
        ui.add_space(4.0);
        field_label(ui, "Ao clicar na caixa");
        let mut click = info.click;
        let effect = match click {
            ClickAction::Efeito(t) => t,
            _ => TransitionConfig::new(TransitionKind::Fade, 500),
        };
        let channel = match click {
            ClickAction::Overlay(n) => n,
            _ => 1,
        };
        let kind_label = |c: ClickAction| match c {
            ClickAction::Preview => "Pôr no Preview",
            ClickAction::Cut => "Cut no Output",
            ClickAction::QuickPlay => "Quick Play no Output",
            ClickAction::Efeito(_) => "Efeito próprio",
            ClickAction::Overlay(_) => "Overlay (camada)",
        };
        ComboBox::from_id_salt(("clique", info.id.raw()))
            .width(ui.available_width())
            .selected_text(kind_label(click))
            .show_ui(ui, |ui| {
                for option in [
                    ClickAction::Preview,
                    ClickAction::Cut,
                    ClickAction::QuickPlay,
                    ClickAction::Efeito(effect),
                    ClickAction::Overlay(channel),
                ] {
                    let chosen = std::mem::discriminant(&option) == std::mem::discriminant(&click);
                    if ui.selectable_label(chosen, kind_label(option)).clicked() {
                        click = option;
                    }
                }
            });
        // Efeito e duração, ou a camada: na linha de baixo (a coluna é estreita).
        let has_options = matches!(click, ClickAction::Efeito(_) | ClickAction::Overlay(_));
        if has_options {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if let ClickAction::Efeito(t) = &mut click {
                    field_label(ui, "Efeito");
                    ComboBox::from_id_salt(("clique-efeito", info.id.raw()))
                        .width(90.0)
                        .selected_text(t.kind.label())
                        .show_ui(ui, |ui| {
                            for k in TransitionKind::ALL {
                                if k != TransitionKind::Cut {
                                    ui.selectable_value(&mut t.kind, k, k.label());
                                }
                            }
                        });
                    ui.add(
                        egui::DragValue::new(&mut t.duration_ms)
                            .range(0..=10_000)
                            .speed(10)
                            .suffix(" ms"),
                    );
                }
                if let ClickAction::Overlay(n) = &mut click {
                    field_label(ui, "Camada");
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for ch in 1..=sintonia_engine::core::overlay::OVERLAY_CHANNELS as u8 {
                        let fill = (*n == ch).then(color::info);
                        if labeled_button(ui, None, &ch.to_string(), vec2(30.0, 24.0), fill, true)
                            .on_hover_text(format!("Camada {ch} do Overlay"))
                            .clicked()
                        {
                            *n = ch;
                        }
                    }
                }
            });
        }
        let hint = match click {
            ClickAction::Preview => "Padrão: o clique põe a entrada no Preview.",
            ClickAction::Overlay(_) => {
                "Cada clique liga ou tira a entrada nessa camada do Output, com o efeito da \
                 camada (como o botão da camada na caixa)."
            }
            _ => {
                "O clique leva direto ao ar (a caixa mostra \"Clique: …\" em vermelho). O botão \
                 direito continua com \"Enviar para o Preview\"."
            }
        };
        ui.label(RichText::new(hint).size(12.0).color(color::text_dim()));
        if click != info.click {
            self.engine.set_input_click(info.id, click);
        }
    }

    /// Entradas ao vivo: o sinal que está chegando e, nas câmeras, o tamanho,
    /// o fps e o formato pedidos (trocar reabre só esta câmera); no NDI, a
    /// qualidade da recepção (trocar reconecta só esta entrada).
    fn signal_section(&mut self, ui: &mut egui::Ui, info: &InputInfo) {
        let live = matches!(
            info.kind,
            InputKind::Camera
                | InputKind::Blackmagic
                | InputKind::Ndi
                | InputKind::Stream
                | InputKind::Screen
                | InputKind::Browser
        );
        if !live {
            return;
        }
        let id = info.id;
        ui.add_space(4.0);
        if info.kind == InputKind::Camera
            && let Some(camera) = self.engine.camera_format(id)
        {
            field_label(ui, "Captura da câmera");
            let mut setting = camera.setting;
            let changed = crate::dialogs::camera_format::picker(
                ui,
                &format!("captura-{}", id.raw()),
                &camera.modes,
                &mut setting,
                &self.engine.format(),
            );
            if changed && let Err(e) = self.engine.set_camera_format(id, setting) {
                self.toasts.error(format!("Câmera: {e}"));
            }
        }
        if info.kind == InputKind::Ndi
            && let Some(mut quality) = self.engine.ndi_quality(id)
        {
            field_label(ui, "Qualidade do NDI");
            if crate::dialogs::ndi_quality_combo(
                ui,
                &format!("ndi-qualidade-{}", id.raw()),
                &mut quality,
            ) && let Err(e) = self.engine.set_ndi_quality(id, quality)
            {
                self.toasts.error(format!("NDI: {e}"));
            }
        }
        let signal = self
            .engine
            .input_signal(id)
            .unwrap_or_else(|| "aguardando o sinal…".to_owned());
        ui.label(
            RichText::new(format!("Recebendo: {signal}"))
                .size(12.0)
                .color(color::text_dim()),
        );
    }

    /// Aba Áudio: medidor, mudo, volume, ganho, canais (clonar esquerdo ou
    /// direito nos dois lados, mono, inverter), áudio automático e áudio de
    /// outra entrada.
    pub(crate) fn audio_tab(&mut self, ui: &mut egui::Ui, info: &InputInfo) {
        let id = info.id;
        if info.kind == InputKind::Title {
            self.title_audio(ui, info);
            return;
        }
        let video_like = info.has_video
            || matches!(
                info.kind,
                InputKind::Camera | InputKind::Blackmagic | InputKind::Ndi
            );
        if video_like && info.audio_users.is_empty() {
            field_label(ui, "Áudio desta entrada");
            let candidates = self.audio_candidates(info);
            let current = info
                .audio_from
                .and_then(|from| candidates.iter().find(|(i, _)| *i == from))
                .map_or_else(|| "Próprio".to_owned(), |(_, t)| format!("Entrada {t}"));
            let mut chosen = info.audio_from;
            ComboBox::from_id_salt(("audio-de", id.raw()))
                .width(ui.available_width())
                .selected_text(current)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, None, "Próprio");
                    for (cid, title) in &candidates {
                        ui.selectable_value(&mut chosen, Some(*cid), format!("Entrada {title}"));
                    }
                });
            if chosen != info.audio_from
                && let Err(e) = self.engine.set_audio_source(id, chosen)
            {
                self.toasts.error(format!("Áudio: {e}"));
            }
            ui.add_space(4.0);
        }
        if let Some(from) = info.audio_from {
            let number = self
                .snapshot
                .inputs
                .iter()
                .find(|i| i.id == from)
                .map(|i| i.number);
            ui.label(
                RichText::new(
                    "Esta entrada usa o áudio de outra: volume, ganho e canais \
                     são ajustados lá.",
                )
                .color(color::text_dim())
                .size(12.0),
            );
            if let Some(n) = number
                && ui.button(format!("Abrir a entrada {n}")).clicked()
            {
                self.props_switch = Some(from);
            }
            return;
        }
        if !info.has_audio {
            ui.label(
                RichText::new("Esta entrada não tem som.")
                    .color(color::text_dim())
                    .size(12.0),
            );
            return;
        }

        // Medidor e mudo.
        ui.horizontal(|ui| {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width() - 70.0, 14.0), Sense::hover());
            crate::widgets::paint_horizontal_meter(ui, rect, info.levels);
            let mut muted = info.muted;
            let text = if muted { "Mudo" } else { "Som" };
            if ui
                .add(
                    egui::Button::new(text)
                        .selected(muted)
                        .min_size(vec2(62.0, 22.0)),
                )
                .on_hover_text("Liga e desliga o som desta entrada")
                .clicked()
            {
                muted = !muted;
                let _ = self.engine.set_muted(id, muted);
            }
        });
        ui.add_space(4.0);
        field_label(ui, "Volume");
        let mut vol = info.volume * 100.0;
        ui.spacing_mut().slider_width = ui.available_width() - 70.0;
        if ui
            .add(
                egui::Slider::new(&mut vol, 0.0..=200.0)
                    .suffix(" %")
                    .fixed_decimals(0),
            )
            .changed()
        {
            let _ = self.engine.set_volume(id, vol / 100.0);
        }
        field_label(ui, "Ganho (microfone fraco)");
        let mut gain = info.gain_db;
        if ui
            .add(
                egui::Slider::new(&mut gain, 0.0..=sintonia_engine::core::audio::MAX_GAIN_DB)
                    .suffix(" dB")
                    .fixed_decimals(1)
                    .virgula(),
            )
            .on_hover_text("Aumenta o som antes do volume; vale também no MultiCorder.")
            .changed()
        {
            let _ = self.engine.set_audio_gain_db(id, gain);
        }
        ui.add_space(6.0);
        field_label(ui, "Canais");
        let mut mode = info.channel_mode;
        for m in sintonia_engine::core::audio::ChannelMode::ALL {
            radio_value(ui, &mut mode, m, m.label());
        }
        if mode != info.channel_mode {
            let _ = self.engine.set_channel_mode(id, mode);
        }
        ui.label(
            RichText::new(
                "Microfone ligado só num lado da placa? Use \"Esquerdo nos dois \
                 lados\" (ou direito) para o som sair dos dois lados.",
            )
            .color(color::text_dim())
            .size(11.5),
        );
        ui.add_space(6.0);
        if info.audio_users.is_empty() {
            let mut follow = info.audio_follow_video;
            if checkbox(ui, &mut follow, "Áudio automático (só toca no ar)").changed() {
                let _ = self.engine.set_audio_follow_video(id, follow);
            }
        } else {
            ui.label(
                RichText::new(format!(
                    "Áudio usado pelas entradas {}: toca enquanto qualquer uma delas \
                     está no Output, e trocar entre elas não corta o som.",
                    self.input_numbers(&info.audio_users)
                ))
                .color(color::text_dim())
                .size(12.0),
            );
        }
    }

    fn input_monitor_windows(&mut self, ctx: &egui::Context) {
        let alive: Vec<InputId> = self.snapshot.inputs.iter().map(|i| i.id).collect();
        self.input_monitors.retain(|id| alive.contains(id));
        let mut closed = Vec::new();
        for id in self.input_monitors.clone() {
            let title = self.input_title(id).unwrap_or_default();
            let mut open = true;
            egui::Window::new(RichText::new(title).font(theme::titulo(14.0)))
                .id(egui::Id::unique(("monitor-entrada", id.raw())))
                .default_size([480.0, 270.0])
                .min_size([240.0, 135.0])
                .resizable(true)
                .collapsible(false)
                .open(&mut open)
                .show(ctx, |ui| {
                    let size = ui.available_size().max(vec2(240.0, 135.0));
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    paint_frame(ui, rect, self.textures.monitor(id));
                });
            if !open {
                closed.push(id);
            }
        }
        self.input_monitors.retain(|id| !closed.contains(id));
    }
}
