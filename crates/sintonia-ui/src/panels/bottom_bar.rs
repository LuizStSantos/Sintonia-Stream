//! Barra inferior (modelo do vMix): Adicionar Entrada, Gravar, Transmitir (com
//! menu de destinos), ícones à direita e a linha de status com FPS/CPU/loudness.

use egui::{Align, CornerRadius, Layout, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sintonia_engine::EngineError;
use sintonia_engine::core::loudness::format_db;
use sintonia_engine::core::settings::StreamProtocol;
use sintonia_engine::core::state::{OutputInfo, OutputState};
use sintonia_engine::core::time::format_hms;

use crate::app::SintoniaApp;
use crate::dialogs::status_dot;
use crate::icons::Icon;
use crate::theme::{self, color};
use crate::widgets::{fixed_text, labeled_button, paint_fit_text, paint_icon_text, split_button};

fn output_fill(info: &OutputInfo) -> Option<egui::Color32> {
    match info.state {
        OutputState::Running { .. } | OutputState::Starting => Some(color::program()),
        OutputState::Stopping => Some(color::program().gamma_multiply(0.5)),
        OutputState::Error(_) => Some(color::warning().gamma_multiply(0.85)),
        OutputState::Idle => None,
    }
}

fn state_text(info: &OutputInfo) -> String {
    match &info.state {
        OutputState::Idle => "parado".to_owned(),
        OutputState::Starting => "conectando…".to_owned(),
        OutputState::Running { since } => format!("no ar {}", format_hms(since.elapsed())),
        OutputState::Stopping => "finalizando…".to_owned(),
        OutputState::Error(e) => info.note.clone().unwrap_or_else(|| format!("erro: {e}")),
    }
}

/// Botão Transmitir inteiro e a parte da esquerda (o resto é o contador).
const STREAM_W: f32 = 214.0;
const STREAM_LEFT_W: f32 = 152.0;

/// Botão da barra que não coube e foi para o "Mais".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hidden {
    Stream,
    External,
    MultiCorder,
    PlayList,
}

impl SintoniaApp {
    /// Barra inferior no modelo do vMix: Adicionar Entrada; engrenagem + botão
    /// para Gravar, Externa, Transmitir, MultiCorder e PlayList; Composer,
    /// Overlay e os ícones (foto do Output, cadeado) à direita. Mixer de áudio e
    /// MultiView ficam no menu Exibir.
    pub(crate) fn bottom_bar(&mut self, ui: &mut Ui) {
        const H: f32 = 32.0;
        const GEAR_W: f32 = 32.0;
        const ICON_W: f32 = 34.0;
        const MORE_W: f32 = 84.0;
        const ADD_W: f32 = 162.0;
        let full = ui.max_rect();

        // Janela estreita (monitor em pé, tela pequena), nesta ordem: Externa,
        // MultiCorder e PlayList vão para o "Mais"; Composer e Overlay ficam só
        // com o ícone; "Adicionar Entrada" vira só o "+"; e o Transmitir também
        // vai para o "Mais". Gravar e o "Mais" ficam sempre à vista.
        let right_full = 104.0 + 108.0 + ICON_W * 2.0 + 4.0 * 4.0;
        let right_icons = ICON_W * 4.0 + 4.0 * 4.0;
        // Engrenagem + botão + folgas (4 entre eles, 10 depois).
        let record_w = GEAR_W + 4.0 + 124.0 + 4.0 + 10.0;
        let stream_w = GEAR_W + 4.0 + STREAM_W + 4.0 + 10.0;
        let room = |add: f32, right: f32| full.width() - right - 12.0 - (add + 14.0) - record_w;
        let need = stream_w + MORE_W + 8.0;
        let (right_labels, add_label, stream_shown) = if room(ADD_W, right_full) >= need {
            (true, true, true)
        } else if room(ADD_W, right_icons) >= need {
            (false, true, true)
        } else if room(ICON_W, right_icons) >= need {
            (false, false, true)
        } else {
            (false, false, false)
        };

        // Direita: ícones (sempre clicáveis, mesmo com os controles travados).
        let right_w = if right_labels {
            right_full
        } else {
            right_icons
        };
        let right = Rect::from_min_max(pos2(full.max.x - right_w, full.min.y), full.max);
        let mut rui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(right)
                .layout(Layout::right_to_left(Align::Center)),
        );
        rui.spacing_mut().item_spacing.x = 4.0;
        self.bottom_icons(&mut rui, vec2(ICON_W, H), right_labels);

        // Esquerda: ações, recortadas antes dos ícones.
        let left = full.with_max_x(right.min.x - 12.0);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(left)
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.set_clip_rect(left.expand2(vec2(0.0, 4.0)));
        let ui = &mut child;
        if self.locked {
            ui.disable();
        }
        ui.spacing_mut().item_spacing.x = 4.0;
        let (add_text, add_w) = if add_label {
            ("Adicionar Entrada", ADD_W)
        } else {
            ("", ICON_W)
        };
        if labeled_button(ui, Some(Icon::Plus), add_text, vec2(add_w, H), None, true)
            .on_hover_text(
                "Adicionar Entrada: arquivo, câmera, Blackmagic, NDI, stream, microfone, \
                 título, tela do computador, navegador ou gerador (arquivos também podem ser \
                 arrastados para a janela)",
            )
            .clicked()
        {
            self.open_add_input();
        }
        ui.add_space(10.0);
        self.record_button(ui, GEAR_W, H);
        ui.add_space(10.0);
        // Botões só aparecem se couberem inteiros; os que não cabem vão para o
        // botão "Mais".
        let fits = |ui: &Ui, w: f32| ui.available_width() >= w + 8.0;
        let mut hidden: Vec<Hidden> = Vec::new();
        if !stream_shown {
            // Sem lugar nem para o Transmitir: tudo vai para o "Mais".
            hidden.extend([
                Hidden::Stream,
                Hidden::External,
                Hidden::MultiCorder,
                Hidden::PlayList,
            ]);
        } else if fits(ui, GEAR_W + 110.0 + 18.0 + stream_w + MORE_W) {
            self.external_button(ui, GEAR_W, H);
            ui.add_space(10.0);
        } else {
            hidden.push(Hidden::External);
        }
        if stream_shown {
            self.stream_button(ui, GEAR_W, H);
            ui.add_space(10.0);
            // Se o PlayList não couber, sobra espaço para o "Mais".
            let rest = GEAR_W + 124.0 + 10.0 + GEAR_W + 110.0;
            let all_fit = hidden.is_empty() && fits(ui, rest);
            if all_fit || fits(ui, GEAR_W + 124.0 + MORE_W) {
                self.multicorder_button(ui, GEAR_W, H);
                ui.add_space(10.0);
            } else {
                hidden.push(Hidden::MultiCorder);
            }
            if hidden.is_empty() && fits(ui, GEAR_W + 110.0) {
                self.playlist_button(ui, GEAR_W, H);
            } else {
                hidden.push(Hidden::PlayList);
            }
        }
        if !hidden.is_empty() {
            self.more_button(ui, &hidden, vec2(MORE_W, H));
        }
    }

    /// "Mais": os botões que não couberam na barra (telas menores).
    fn more_button(&mut self, ui: &mut Ui, hidden: &[Hidden], size: egui::Vec2) {
        // Estado copiado antes: o menu muda `self` ao clicar.
        let state = (
            self.snapshot.streams.iter().any(|s| s.state.is_active()),
            !self.snapshot.external.is_empty(),
            !self.snapshot.multicorder.is_empty(),
            self.snapshot.playlist_current.is_some(),
        );
        let running = move |h: Hidden| match h {
            Hidden::Stream => state.0,
            Hidden::External => state.1,
            Hidden::MultiCorder => state.2,
            Hidden::PlayList => state.3,
        };
        let any = hidden.iter().any(|h| running(*h));
        let names: Vec<&str> = hidden
            .iter()
            .map(|h| match h {
                Hidden::Stream => "Transmitir",
                Hidden::External => "Externa",
                Hidden::MultiCorder => "MultiCorder",
                Hidden::PlayList => "PlayList",
            })
            .collect();
        let resp = labeled_button(
            ui,
            Some(Icon::More),
            "Mais",
            size,
            any.then(color::program),
            true,
        )
        .on_hover_text(format!(
            "{} (não couberam nesta largura de tela)",
            names.join(", ")
        ));
        egui::Popup::menu(&resp)
            .align(egui::RectAlign::TOP_START)
            .show(|ui| {
                crate::menu::menu_spacing(ui);
                for h in hidden {
                    let on = running(*h);
                    let (name, icon) = match h {
                        Hidden::Stream => ("Transmissão", Icon::Broadcast),
                        Hidden::External => ("Externa (NDI/SDI)", Icon::Broadcast),
                        Hidden::MultiCorder => ("MultiCorder", Icon::Record),
                        Hidden::PlayList => ("PlayList", Icon::Play),
                    };
                    let (start, stop, setup) = match h {
                        Hidden::Stream => (
                            "Iniciar a transmissão",
                            "Parar a transmissão",
                            "Configurar a transmissão…",
                        ),
                        Hidden::External => (
                            "Ligar a Externa (NDI/SDI)",
                            "Desligar a Externa (NDI/SDI)",
                            "Configurar a Externa…",
                        ),
                        Hidden::MultiCorder => (
                            "Iniciar o MultiCorder",
                            "Parar o MultiCorder",
                            "Configurar o MultiCorder…",
                        ),
                        Hidden::PlayList => {
                            ("Tocar a PlayList", "Parar a PlayList", "Montar a PlayList…")
                        }
                    };
                    if crate::menu::MenuItem::new(if on { stop } else { start })
                        .icon(icon)
                        .show(ui)
                        .clicked()
                    {
                        ui.close();
                        let result = match h {
                            Hidden::Stream => self.engine.toggle_streaming(),
                            Hidden::External => self.engine.toggle_external(),
                            Hidden::MultiCorder => self.engine.toggle_multicorder(),
                            Hidden::PlayList => {
                                self.engine.toggle_playlist();
                                Ok(())
                            }
                        };
                        match result {
                            Ok(()) => {}
                            Err(EngineError::NoStreamDestination) => {
                                self.toasts.error(
                                    "Configure um destino de transmissão antes de entrar no ar.",
                                );
                                self.open_stream_dialog();
                            }
                            Err(e) => self.toasts.error(format!("{name}: {e}")),
                        }
                    }
                    if crate::menu::MenuItem::new(setup)
                        .icon(Icon::Gear)
                        .show(ui)
                        .clicked()
                    {
                        ui.close();
                        match h {
                            Hidden::Stream => self.open_stream_dialog(),
                            Hidden::External => self.open_external_dialog(),
                            Hidden::MultiCorder => self.open_multicorder_dialog(),
                            Hidden::PlayList => self.playlist_open = true,
                        }
                    }
                    ui.separator();
                }
            });
    }

    /// Engrenagem + Externa (NDI e SDI).
    fn external_button(&mut self, ui: &mut Ui, gear_w: f32, h: f32) {
        if labeled_button(ui, Some(Icon::Gear), "", vec2(gear_w, h), None, true)
            .on_hover_text("Saída Externa: NDI na rede e SDI/HDMI por placa Blackmagic")
            .clicked()
        {
            self.open_external_dialog();
        }
        let outs = self.snapshot.external.clone();
        let fill = if outs
            .iter()
            .any(|(_, i)| matches!(i.state, OutputState::Error(_)))
        {
            Some(color::warning().gamma_multiply(0.85))
        } else if outs.is_empty() {
            None
        } else {
            Some(color::program())
        };
        let label = if outs.is_empty() {
            "Externa".to_owned()
        } else {
            // "NDI", "SDI", "NDI×2+SDI", "NDI+SDI×2" (as que falharam não contam).
            let on = |prefix: &str| {
                outs.iter()
                    .filter(|(l, i)| {
                        l.starts_with(prefix) && !matches!(i.state, OutputState::Error(_))
                    })
                    .count()
            };
            let mut parts = Vec::new();
            match on("NDI") {
                0 => {}
                1 => parts.push("NDI".to_owned()),
                n => parts.push(format!("NDI×{n}")),
            }
            match on("SDI") {
                0 => {}
                1 => parts.push("SDI".to_owned()),
                n => parts.push(format!("SDI×{n}")),
            }
            if parts.is_empty() {
                "Externa".to_owned()
            } else {
                parts.join("+")
            }
        };
        let tip = if outs.is_empty() {
            "Liga a saída Externa (NDI e/ou SDI, configuradas na engrenagem)".to_owned()
        } else {
            outs.iter()
                .map(|(l, i)| format!("{l}: {}", state_text(i)))
                .collect::<Vec<_>>()
                .join("\n")
        };
        if labeled_button(
            ui,
            Some(Icon::Broadcast),
            &label,
            vec2(110.0, h),
            fill,
            true,
        )
        .on_hover_text(tip)
        .clicked()
            && let Err(e) = self.engine.toggle_external()
        {
            self.toasts.error(format!("Externa: {e}"));
        }
    }

    /// Engrenagem + MultiCorder (grava cada entrada marcada num arquivo).
    fn multicorder_button(&mut self, ui: &mut Ui, gear_w: f32, h: f32) {
        if labeled_button(ui, Some(Icon::Gear), "", vec2(gear_w, h), None, true)
            .on_hover_text("MultiCorder: escolher as entradas, formato e pasta")
            .clicked()
        {
            self.open_multicorder_dialog();
        }
        let recs = self.snapshot.multicorder.clone();
        let label = match recs.iter().find_map(|(_, i)| i.state.elapsed()) {
            Some(t) => format!("MC {}", format_hms(t)),
            None => "MultiCorder".to_owned(),
        };
        let fill = if recs
            .iter()
            .any(|(_, i)| matches!(i.state, OutputState::Error(_)))
        {
            Some(color::warning().gamma_multiply(0.85))
        } else if recs.is_empty() {
            None
        } else {
            Some(color::program())
        };
        let tip = if recs.is_empty() {
            "MultiCorder: grava cada entrada marcada num arquivo separado (sem overlays)".to_owned()
        } else {
            recs.iter()
                .map(|(t, i)| format!("{t}: {}", state_text(i)))
                .collect::<Vec<_>>()
                .join("\n")
        };
        if labeled_button(ui, None, &label, vec2(124.0, h), fill, true)
            .on_hover_text(tip)
            .clicked()
            && let Err(e) = self.engine.toggle_multicorder()
        {
            self.toasts.error(format!("MultiCorder: {e}"));
            self.open_multicorder_dialog();
        }
    }

    /// Engrenagem + PlayList (entradas em sequência).
    fn playlist_button(&mut self, ui: &mut Ui, gear_w: f32, h: f32) {
        if labeled_button(ui, Some(Icon::Gear), "", vec2(gear_w, h), None, true)
            .on_hover_text("PlayList: montar a lista, tempos e transições")
            .clicked()
        {
            self.playlist_open = true;
        }
        let current = self.snapshot.playlist_current;
        let status = self.engine.playlist();
        // Tocando: o nome da lista no botão (cortado se for longo).
        let playing = status.playing.and_then(|p| status.lists.get(p).cloned());
        let (label, tip) = match (&playing, current) {
            (Some(name), Some(i)) => {
                let short: String = if name.chars().count() > 12 {
                    format!("{}…", name.chars().take(11).collect::<String>())
                } else {
                    name.clone()
                };
                (
                    short,
                    format!(
                        "Tocando a PlayList {name} (item {}) — clique para parar",
                        i + 1
                    ),
                )
            }
            _ => (
                "PlayList".to_owned(),
                format!(
                    "Inicia a PlayList escolhida ({}); a engrenagem monta as listas",
                    status
                        .lists
                        .get(status.selected)
                        .cloned()
                        .unwrap_or_default()
                ),
            ),
        };
        let fill = current.map(|_| color::preview());
        if labeled_button(ui, None, &label, vec2(110.0, h), fill, true)
            .on_hover_text(tip)
            .clicked()
        {
            if current.is_none() && self.engine.playlist().items.is_empty() {
                self.toasts
                    .info("A PlayList está vazia: monte a lista na engrenagem.");
                self.playlist_open = true;
            } else {
                self.engine.toggle_playlist();
            }
        }
    }

    /// Composer, Overlay, mixer de áudio, multiview, foto do Output e cadeado
    /// (desenhados da direita para a esquerda).
    fn bottom_icons(&mut self, ui: &mut Ui, size: egui::Vec2, labels: bool) {
        let lock_fill = self.locked.then_some(color::accent());
        let lock_icon = if self.locked {
            Icon::Lock
        } else {
            Icon::LockOpen
        };
        let tip = if self.locked {
            "Controles travados (clique para destravar)"
        } else {
            "Travar os controles contra clique acidental"
        };
        if labeled_button(ui, Some(lock_icon), "", size, lock_fill, true)
            .on_hover_text(tip)
            .clicked()
        {
            self.locked = !self.locked;
        }
        let busy = self.photo_rx.is_some();
        if labeled_button(ui, Some(Icon::Photo), "", size, None, !busy)
            .on_hover_text("Foto do Output (PNG na pasta de gravações)")
            .on_disabled_hover_text("Salvando a foto anterior…")
            .clicked()
        {
            self.take_photo();
        }
        let on_air = self
            .snapshot
            .mixer
            .overlays
            .iter()
            .filter(|o| o.is_busy())
            .count();
        let label = match (labels, on_air) {
            (true, 0) => "Overlay".to_owned(),
            (true, n) => format!("Overlay · {n}"),
            (false, 0) => String::new(),
            (false, n) => n.to_string(),
        };
        // Só ícone (tela estreita): o número de camadas no ar fica ao lado dele.
        let overlay_w = match (labels, on_air) {
            (true, _) => 108.0,
            (false, 0) => size.x,
            (false, _) => size.x + 16.0,
        };
        let fill = if on_air > 0 {
            Some(color::program())
        } else {
            self.overlay.channels_open.then(color::info)
        };
        if labeled_button(
            ui,
            Some(Icon::Layers),
            &label,
            vec2(overlay_w, size.y),
            fill,
            true,
        )
        .on_hover_text("Camadas de overlay 1–4: efeito, duração, tempo no ar e o que está no ar")
        .clicked()
        {
            self.overlay.channels_open = !self.overlay.channels_open;
        }
        let composer_fill = self.overlay.composer_open.then(color::info);
        let (composer_text, composer_w) = if labels {
            ("Composer", 104.0)
        } else {
            ("", size.x)
        };
        if labeled_button(
            ui,
            Some(Icon::TextT),
            composer_text,
            vec2(composer_w, size.y),
            composer_fill,
            true,
        )
        .on_hover_text("Composer: desenhar os modelos de título (camadas de texto, imagem e forma)")
        .clicked()
        {
            if self.overlay.composer_open {
                self.overlay.composer_open = false;
            } else {
                self.open_composer(None);
            }
        }
    }

    /// Linha de status embaixo de tudo: formato, FPS, render, CPU, perdidos e loudness.
    pub(crate) fn status_bar(&self, ui: &mut Ui) {
        let stats = self.snapshot.mixer.stats;
        let l = self.snapshot.mixer.loudness;
        let fps_ok = stats.fps + 1.0 >= self.engine.format().fps() as f32;
        let mono = egui::FontId::monospace(11.5);
        let dim = color::text_dim();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // Larguras fixas: os números mudam sem empurrar os vizinhos.
            fixed_text(
                ui,
                vec2(118.0, 18.0),
                self.engine.format().label(),
                egui::FontId::monospace(11.5),
                color::preview(),
                egui::Align2::LEFT_CENTER,
            );
            fixed_text(
                ui,
                vec2(70.0, 18.0),
                format!("FPS {:.0}", stats.fps),
                mono.clone(),
                if fps_ok { dim } else { color::warning() },
                egui::Align2::LEFT_CENTER,
            );
            fixed_text(
                ui,
                vec2(128.0, 18.0),
                format!("Render {:.1} ms", stats.render_time_ms).replace('.', ","),
                mono.clone(),
                dim,
                egui::Align2::LEFT_CENTER,
            );
            let cpu = self
                .snapshot
                .cpu_percent
                .map_or("CPU —".to_owned(), |c| format!("CPU {c:.0}%"));
            fixed_text(
                ui,
                vec2(84.0, 18.0),
                cpu,
                mono.clone(),
                dim,
                egui::Align2::LEFT_CENTER,
            );
            fixed_text(
                ui,
                vec2(120.0, 18.0),
                format!("Perdidos {}", stats.dropped_frames),
                mono.clone(),
                dim,
                egui::Align2::LEFT_CENTER,
            );
            if self.locked {
                fixed_text(
                    ui,
                    vec2(140.0, 18.0),
                    "CONTROLES TRAVADOS",
                    mono.clone(),
                    color::accent(),
                    egui::Align2::LEFT_CENTER,
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                fixed_text(
                    ui,
                    vec2(170.0, 18.0),
                    format!("Master {} LUFS", format_db(l.integrated)),
                    mono,
                    crate::dialogs::loudness_color(l.in_target()),
                    egui::Align2::RIGHT_CENTER,
                );
            });
        });
    }

    /// Salva o quadro atual do Output em PNG (fora da thread da interface).
    fn take_photo(&mut self) {
        if self.photo_rx.is_some() {
            return;
        }
        let dir = self.engine.settings().recording.directory;
        let name = chrono::Local::now()
            .format("Sintonia Foto %Y-%m-%d %H-%M-%S.png")
            .to_string();
        let path = dir.join(name);
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.egui_ctx.clone();
        let engine = std::sync::Arc::clone(&self.engine);
        let spawned = std::thread::Builder::new()
            .name("sintonia-foto".into())
            .spawn(move || {
                // Com a janela mostrando da placa, o quadro da memória pode
                // estar parado: espera um lido de verdade (alguns quadros).
                let Some(frame) = engine.program_snapshot(std::time::Duration::from_secs(1)) else {
                    let _ = tx.send(Err("ainda não há imagem no Output.".to_owned()));
                    ctx.request_repaint();
                    return;
                };
                let result = std::fs::create_dir_all(&dir)
                    .map_err(|e| e.to_string())
                    .and_then(|()| {
                        image::save_buffer(
                            &path,
                            frame.data(),
                            frame.width(),
                            frame.height(),
                            image::ColorType::Rgba8,
                        )
                        .map_err(|e| e.to_string())
                    })
                    .map(|()| path);
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.photo_rx = Some(rx),
            Err(e) => self.toasts.error(format!("Foto: {e}")),
        }
    }

    /// Resultado da foto do Output (aviso com o caminho do arquivo).
    pub(crate) fn collect_photo(&mut self) {
        let Some(rx) = &self.photo_rx else { return };
        match rx.try_recv() {
            Ok(Ok(path)) => {
                self.photo_rx = None;
                self.toasts.info(format!("Foto salva: {}", path.display()));
            }
            Ok(Err(e)) => {
                self.photo_rx = None;
                self.toasts.error(format!("Foto: {e}"));
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.photo_rx = None,
        }
    }

    /// Engrenagem (configurações) + Gravar.
    fn record_button(&mut self, ui: &mut Ui, gear_w: f32, h: f32) {
        if labeled_button(ui, Some(Icon::Gear), "", vec2(gear_w, h), None, true)
            .on_hover_text("Configurações de gravação")
            .clicked()
        {
            self.open_recording_dialog();
        }
        let rec = self.snapshot.recording.clone();
        let rec_label = match rec.state.elapsed() {
            Some(t) => format!("REC {}", format_hms(t)),
            None => "Gravar".to_owned(),
        };
        let button = labeled_button(
            ui,
            Some(Icon::Record),
            &rec_label,
            vec2(124.0, h),
            output_fill(&rec),
            true,
        );
        // A dica (com as camadas fora da gravação) só é montada com o mouse em cima.
        let button = if button.hovered() {
            let off: Vec<String> = self
                .engine
                .settings()
                .recording
                .overlays
                .iter()
                .enumerate()
                .filter(|(_, on)| !**on)
                .map(|(i, _)| (i + 1).to_string())
                .collect();
            let clean = if off.is_empty() {
                String::new()
            } else {
                let camadas = if off.len() == 1 {
                    "a camada"
                } else {
                    "as camadas"
                };
                format!("\nGravação limpa: sem {camadas} {}", off.join(", "))
            };
            button.on_hover_text(format!(
                "Gravação: {}\n{}{clean}",
                state_text(&rec),
                rec.detail
            ))
        } else {
            button
        };
        if button.clicked()
            && let Err(e) = self.engine.toggle_recording()
        {
            self.toasts.error(format!("Gravação: {e}"));
        }
    }

    /// Engrenagem + [ Transmitir | ⌃ 2/5 ]: um botão só, dividido por uma linha.
    /// A esquerda liga/desliga todos os destinos habilitados; a direita (com o
    /// contador de destinos no ar) abre a lista de destinos.
    fn stream_button(&mut self, ui: &mut Ui, gear_w: f32, h: f32) {
        if labeled_button(ui, Some(Icon::Gear), "", vec2(gear_w, h), None, true)
            .on_hover_text("Configurações de transmissão")
            .clicked()
        {
            self.open_stream_dialog();
        }
        let streams = self.snapshot.streams.clone();
        let running = streams
            .iter()
            .filter(|s| matches!(s.state, OutputState::Running { .. }))
            .count();
        let reconnecting = streams.iter().any(|s| s.note.is_some());
        let busy = streams
            .iter()
            .any(|s| s.state.is_active() || matches!(s.state, OutputState::Error(_)));
        let label = match streams.iter().find_map(|s| s.state.elapsed()) {
            Some(t) => format!("AO VIVO {}", format_hms(t)),
            None if reconnecting => "Reconectando…".to_owned(),
            None => "Transmitir".to_owned(),
        };
        let fill = if running > 0 {
            Some(color::program())
        } else if busy {
            Some(color::warning().gamma_multiply(0.85))
        } else {
            None
        };
        let (main, caret, left, right) = split_button(ui, vec2(STREAM_W, h), STREAM_LEFT_W, fill);
        let fg = if !ui.is_enabled() {
            color::text_faint()
        } else if fill.is_some() {
            color::on_color()
        } else {
            color::text()
        };
        paint_icon_text(
            ui,
            left,
            Some(Icon::Broadcast),
            &label,
            theme::forte(13.0),
            fg,
        );
        paint_icon_text(
            ui,
            right,
            Some(Icon::ChevronUp),
            &format!("{running}/{}", streams.len()),
            theme::forte(13.0),
            fg,
        );
        let main = main.on_hover_text("Liga/desliga todos os destinos habilitados");
        let caret = caret.on_hover_text("Destinos de transmissão (no ar / total)");
        if main.clicked() {
            match self.engine.toggle_streaming() {
                Ok(()) => {}
                Err(EngineError::NoStreamDestination) => {
                    self.toasts
                        .error("Configure um destino de transmissão antes de entrar no ar.");
                    self.open_stream_dialog();
                }
                Err(e) => self.toasts.error(format!("Transmissão: {e}")),
            }
        }
        egui::Popup::menu(&caret)
            .align(egui::RectAlign::TOP_START)
            .width(420.0)
            .show(|ui| self.destinations_menu(ui));
    }

    fn destinations_menu(&mut self, ui: &mut Ui) {
        ui.set_width(420.0);
        // O estilo de menu deixa os botões sem moldura; aqui eles precisam parecer botões.
        ui.style_mut().visuals.widgets = ui.ctx().global_style().visuals.widgets.clone();
        ui.style_mut().spacing.button_padding = ui.ctx().global_style().spacing.button_padding;
        crate::menu::menu_header(ui, "Destinos de transmissão");
        let settings = self.engine.settings();
        let streams = self.snapshot.streams.clone();
        for (i, info) in streams.iter().enumerate() {
            let Some(dest) = settings.stream.destinations.get(i) else {
                continue;
            };
            let (dot, line) = crate::dialogs::stream_status_line(info);
            let service = if !dest.is_configured() {
                "não configurado".to_owned()
            } else {
                match (dest.service.default_url(), dest.protocol) {
                    (Some(_), _) => dest.service.label().to_owned(),
                    (None, StreamProtocol::Srt) => "SRT (servidor próprio)".to_owned(),
                    (None, StreamProtocol::Rtmp) => "RTMP (servidor próprio)".to_owned(),
                }
            };
            let name = if dest.name.trim().is_empty() {
                service
            } else {
                format!("{} — {service}", dest.name.trim())
            };
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
            let painter = ui.painter_at(rect);
            if ui.rect_contains_pointer(rect) {
                painter.rect_filled(rect, CornerRadius::same(7), color::panel_2());
            }
            status_dot(ui, pos2(rect.min.x + 12.0, rect.center().y), dot);
            let text_w = rect.width() - 26.0 - 96.0;
            // Formato do destino: 16:9 ou 9:16 (a saída vertical).
            let tag_tone = if dest.format.is_vertical() {
                color::info()
            } else {
                color::text_faint()
            };
            let tag = crate::kit::paint_chip_right(
                &painter,
                pos2(rect.min.x + 26.0 + text_w, rect.min.y + 14.0),
                dest.format.tag(),
                tag_tone,
            );
            paint_fit_text(
                &painter,
                pos2(rect.min.x + 26.0, rect.min.y + 14.0),
                egui::Align2::LEFT_CENTER,
                format!("{} · {name}", i + 1),
                theme::forte(13.5),
                if dest.enabled {
                    color::text()
                } else {
                    color::text_dim()
                },
                tag.min.x - 8.0 - (rect.min.x + 26.0),
            );
            let detail = match &info.state {
                OutputState::Idle if dest.is_configured() => {
                    format!("parado — {}", dest.display_url())
                }
                OutputState::Idle => "abra as configurações para cadastrar".to_owned(),
                _ => line,
            };
            paint_fit_text(
                &painter,
                pos2(rect.min.x + 26.0, rect.min.y + 32.0),
                egui::Align2::LEFT_CENTER,
                detail,
                egui::FontId::monospace(11.0),
                color::text_dim(),
                text_w,
            );
            let busy = info.state.is_active() || matches!(info.state, OutputState::Error(_));
            let btn_rect = egui::Rect::from_min_size(
                pos2(rect.max.x - 86.0, rect.center().y - 13.0),
                vec2(80.0, 26.0),
            );
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(btn_rect));
            let (label, fill) = if busy {
                ("Parar", Some(color::program()))
            } else {
                ("Iniciar", None)
            };
            if labeled_button(
                &mut child,
                None,
                label,
                vec2(80.0, 26.0),
                fill,
                dest.is_configured(),
            )
            .clicked()
                && let Err(e) = self.engine.toggle_stream_destination(i)
            {
                self.toasts.error(format!("{}: {e}", dest.label(i)));
            }
            let _ = painter.rect_stroke(
                rect,
                CornerRadius::same(7),
                Stroke::NONE,
                StrokeKind::Inside,
            );
        }
        ui.separator();
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 8.0) / 3.0;
            if ui
                .add(egui::Button::new("Iniciar todos").min_size(vec2(w, 28.0)))
                .clicked()
            {
                ui.close();
                if let Err(e) = self.engine.start_streaming() {
                    self.toasts.error(format!("Transmissão: {e}"));
                }
            }
            if ui
                .add(egui::Button::new("Parar todos").min_size(vec2(w, 28.0)))
                .clicked()
            {
                ui.close();
                self.engine.stop_streaming();
            }
            if ui
                .add(egui::Button::new("Configurações…").min_size(vec2(w, 28.0)))
                .clicked()
            {
                ui.close();
                self.open_stream_dialog();
            }
        });
    }
}
