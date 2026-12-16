//! Janela "Adicionar Entrada" (estilo vMix): Arquivo, Câmera, Blackmagic, NDI,
//! Stream, Áudio, Título, Tela, Navegador e Gerador, com a lista de
//! dispositivos ao vivo e a escolha do áudio.

use std::time::{Duration, Instant};

use egui::{ComboBox, CornerRadius, RichText, Sense, Ui, pos2, vec2};
use sintonia_engine::core::InputId;
use sintonia_engine::core::camera::CameraSetting;
use sintonia_engine::core::capture::{
    AudioChoice, CaptureDevice, CaptureRequest, DeviceCategory, VideoChoice,
};
use sintonia_engine::core::ndi::NdiQuality;
use sintonia_engine::core::state::InputKind;

use super::{CONTENT_MARGIN, FOOTER_MARGIN, field_label, primary_button, secondary_button};
use crate::app::SintoniaApp;
use crate::icons::{Icon, kind_icon};
use crate::theme::{self, color};
use crate::widgets::CenteredWindow;
use crate::widgets::{labeled_button, paint_fit_text, radio_value};

/// Dá para escolher o monitor da captura de tela? No Linux (X11) a captura é
/// sempre a área de trabalho inteira, então escolher não mudaria nada.
const PICK_MONITOR: bool = cfg!(target_os = "windows") || cfg!(target_os = "macos");

/// Intervalo de atualização da lista de dispositivos com a janela aberta.
const REFRESH_EVERY: Duration = Duration::from_millis(1000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AddTab {
    Arquivo,
    Camera,
    Blackmagic,
    Ndi,
    Stream,
    Audio,
    Titulo,
    Tela,
    Navegador,
    Gerador,
}

impl AddTab {
    const ALL: [Self; 10] = [
        Self::Arquivo,
        Self::Camera,
        Self::Blackmagic,
        Self::Ndi,
        Self::Stream,
        Self::Audio,
        Self::Titulo,
        Self::Tela,
        Self::Navegador,
        Self::Gerador,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Arquivo => "Arquivo",
            Self::Camera => "Câmera",
            Self::Blackmagic => "Blackmagic",
            Self::Ndi => "NDI",
            Self::Stream => "Stream / URL",
            Self::Audio => "Microfone / Áudio",
            Self::Titulo => "Título",
            Self::Tela => "Tela do computador",
            Self::Navegador => "Navegador",
            Self::Gerador => "Gerador",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Self::Arquivo => "vídeo, imagem ou áudio do computador",
            Self::Camera => "webcams USB, câmeras virtuais e placas de captura",
            Self::Blackmagic => "DeckLink, UltraStudio e Intensity (SDI/HDMI)",
            Self::Ndi => "fontes NDI na rede local",
            Self::Stream => "SRT, RTMP, RTSP, HLS, HTTP e UDP",
            Self::Audio => "entrada P2, microfone USB, placa de som, ASIO",
            Self::Titulo => "terço inferior, relógio, letreiro… feitos no Composer",
            Self::Tela if PICK_MONITOR => "um monitor inteiro (slides, navegador, programas)",
            Self::Tela => "a área de trabalho inteira (slides, navegador, programas)",
            Self::Navegador => "uma página da internet: YouTube, placar, chat, site",
            Self::Gerador => "barras de cor e tom de teste",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Arquivo => Icon::Folder,
            Self::Camera => kind_icon(InputKind::Camera),
            Self::Blackmagic => kind_icon(InputKind::Blackmagic),
            Self::Ndi => kind_icon(InputKind::Ndi),
            Self::Stream => kind_icon(InputKind::Stream),
            Self::Audio => kind_icon(InputKind::AudioDevice),
            Self::Titulo => kind_icon(InputKind::Title),
            Self::Tela => kind_icon(InputKind::Screen),
            Self::Navegador => kind_icon(InputKind::Browser),
            Self::Gerador => kind_icon(InputKind::Generator),
        }
    }

    fn category(self) -> Option<DeviceCategory> {
        match self {
            Self::Camera => Some(DeviceCategory::Camera),
            Self::Blackmagic => Some(DeviceCategory::Blackmagic),
            Self::Ndi => Some(DeviceCategory::Ndi),
            Self::Audio => Some(DeviceCategory::Audio),
            Self::Arquivo
            | Self::Gerador
            | Self::Stream
            | Self::Titulo
            | Self::Tela
            | Self::Navegador => None,
        }
    }

    /// Mensagem quando não há nenhum dispositivo desta categoria.
    fn empty_hint(self) -> &'static str {
        match self {
            Self::Camera => {
                "Nenhuma câmera encontrada. Conecte a webcam USB ou ligue a câmera virtual \
                 (OBS, NVIDIA Broadcast, Camo…) — ela aparece aqui sozinha."
            }
            Self::Blackmagic => {
                "Nenhuma placa Blackmagic encontrada. Instale o Blackmagic Desktop Video \
                 (driver da placa) e reinicie o Sintonia Stream."
            }
            Self::Ndi => {
                "Nenhuma fonte NDI encontrada ainda. Clique em Atualizar para procurar de novo, \
                 confira se o NDI Tools/NDI Runtime está instalado e se o emissor está na mesma \
                 rede — ou digite a fonte abaixo."
            }
            Self::Audio => {
                "Nenhum dispositivo de áudio encontrado. Conecte o microfone (P2 ou USB) ou \
                 a interface de áudio."
            }
            Self::Arquivo
            | Self::Gerador
            | Self::Stream
            | Self::Titulo
            | Self::Tela
            | Self::Navegador => "",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Generator {
    BarsAndTone,
    Bars,
    Tone,
}

pub(crate) struct AddInputDialog {
    tab: AddTab,
    /// Dispositivo escolhido (chave), na aba atual.
    selected: Option<String>,
    title: String,
    audio: AudioChoice,
    generator: Generator,
    /// Tela do computador: monitor (a partir de 0) e se mostra o ponteiro.
    screen_monitor: u32,
    screen_cursor: bool,
    devices: Vec<CaptureDevice>,
    refreshed: Option<Instant>,
    /// Endereço do stream (aba Stream / URL).
    url: String,
    /// Fonte NDI digitada (quando não aparece na lista).
    ndi_name: String,
    ndi_addr: String,
    /// Qualidade da recepção NDI (alta = imagem completa).
    ndi_quality: NdiQuality,
    /// A descoberta NDI já foi reiniciada ao abrir a aba (uma vez por janela).
    ndi_kicked: bool,
    /// Altura do que fica embaixo da lista de dispositivos (título, formato,
    /// áudio, NDI digitado), medida no quadro anterior: a lista encolhe para
    /// tudo caber e a janela (centralizada) não cresce nem "pula".
    below_list: f32,
    /// Modelo do Composer escolhido na aba Título.
    title_model: Option<u32>,
    /// Blackmagic: formato do sinal e conexão (vazio = automático).
    card_mode: String,
    card_connection: String,
    /// Câmera: tamanho, fps e formato (automático = o melhor para o projeto).
    camera_setting: CameraSetting,
    /// Navegador: endereço, tamanho próprio (desligado = o do projeto) e fundo.
    web_url: String,
    web_custom_size: bool,
    web_width: u32,
    web_height: u32,
    web_transparent: bool,
    /// O auxiliar do navegador existe nesta instalação (olhado uma vez, fora
    /// do quadro a quadro: é uma consulta ao disco).
    web_available: Option<bool>,
}

impl AddInputDialog {
    pub(crate) fn new(tab: AddTab) -> Self {
        Self {
            tab,
            selected: None,
            title: String::new(),
            audio: AudioChoice::None,
            generator: Generator::BarsAndTone,
            screen_monitor: 0,
            screen_cursor: true,
            devices: Vec::new(),
            refreshed: None,
            url: String::new(),
            ndi_name: String::new(),
            ndi_addr: String::new(),
            ndi_quality: NdiQuality::Alta,
            ndi_kicked: false,
            below_list: 0.0,
            title_model: None,
            card_mode: String::new(),
            card_connection: String::new(),
            camera_setting: CameraSetting::AUTO,
            web_url: String::new(),
            web_custom_size: false,
            web_width: 1920,
            web_height: 1080,
            web_transparent: false,
            web_available: None,
        }
    }

    pub(crate) fn tab(&self) -> AddTab {
        self.tab
    }

    fn refresh(&mut self, app: &SintoniaApp, force: bool) {
        if force || self.refreshed.is_none_or(|t| t.elapsed() >= REFRESH_EVERY) {
            self.devices = app.engine.capture_devices();
            self.refreshed = Some(Instant::now());
            // O escolhido sumiu (desplugado)? Limpa a escolha.
            if let Some(key) = &self.selected
                && !self.devices.iter().any(|d| &d.key == key)
            {
                self.selected = None;
            }
            if let AudioChoice::Device(key) = &self.audio
                && !self.devices.iter().any(|d| &d.key == key)
            {
                self.audio = AudioChoice::None;
            }
        }
    }

    fn select_tab(&mut self, tab: AddTab) {
        if self.tab != tab {
            self.tab = tab;
            self.selected = None;
            self.title.clear();
            // Stream, NDI e Navegador trazem o áudio junto.
            self.audio = if matches!(tab, AddTab::Stream | AddTab::Ndi | AddTab::Navegador) {
                AudioChoice::Embedded
            } else {
                AudioChoice::None
            };
        }
    }

    /// Ao escolher um vídeo, sugere o áudio: embutido (Blackmagic/NDI) ou o
    /// microfone com o mesmo nome da câmera (ex.: "Microfone (C920)").
    fn select_device(&mut self, device: &CaptureDevice) {
        if self.selected.as_ref() != Some(&device.key) {
            self.camera_setting = CameraSetting::AUTO;
        }
        self.selected = Some(device.key.clone());
        self.audio = if device.category.has_embedded_audio() {
            AudioChoice::Embedded
        } else if device.category == DeviceCategory::Camera {
            self.matching_microphone(device)
                .map_or(AudioChoice::None, AudioChoice::Device)
        } else {
            AudioChoice::None
        };
    }

    fn matching_microphone(&self, camera: &CaptureDevice) -> Option<String> {
        const GENERIC: [&str; 8] = [
            "camera",
            "câmera",
            "webcam",
            "video",
            "vídeo",
            "usb",
            "virtual",
            "integrated",
        ];
        let words: Vec<String> = camera
            .name
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() >= 4 && !GENERIC.contains(w))
            .map(str::to_owned)
            .collect();
        self.devices
            .iter()
            .filter(|d| d.category == DeviceCategory::Audio)
            .find(|d| {
                let name = d.name.to_lowercase();
                words.iter().any(|w| name.contains(w.as_str()))
            })
            .map(|d| d.key.clone())
    }

    /// Por que o "Adicionar" está apagado (dica ao passar o mouse).
    fn missing_reason(&self) -> &'static str {
        match self.tab {
            AddTab::Arquivo => "Use \"Escolher arquivos…\" acima.",
            AddTab::Titulo => "Escolha um modelo de título na lista.",
            AddTab::Camera => "Escolha uma câmera na lista.",
            AddTab::Blackmagic => "Escolha uma placa na lista.",
            AddTab::Ndi => "Escolha uma fonte na lista ou digite o nome ou o endereço dela.",
            AddTab::Audio => "Escolha um microfone ou dispositivo de áudio na lista.",
            AddTab::Stream => "Digite um endereço válido (rtmp://, srt://, rtsp://, http://…).",
            AddTab::Navegador if self.web_available != Some(true) => {
                "O navegador não está disponível neste computador."
            }
            AddTab::Navegador | AddTab::Tela | AddTab::Gerador => "Confira os campos acima.",
        }
    }

    fn request(&self) -> Option<CaptureRequest> {
        let title = Some(self.title.trim().to_owned()).filter(|t| !t.is_empty());
        let request = match self.tab {
            AddTab::Arquivo | AddTab::Titulo => return None,
            AddTab::Gerador => CaptureRequest {
                video: (self.generator != Generator::Tone).then_some(VideoChoice::ColorBars),
                audio: if self.generator == Generator::Bars {
                    AudioChoice::None
                } else {
                    AudioChoice::Tone
                },
                title,
            },
            AddTab::Tela => CaptureRequest {
                video: Some(VideoChoice::Screen {
                    monitor: self.screen_monitor,
                    cursor: self.screen_cursor,
                }),
                audio: AudioChoice::None,
                title,
            },
            AddTab::Audio => CaptureRequest {
                video: None,
                audio: AudioChoice::Device(self.selected.clone()?),
                title,
            },
            AddTab::Navegador => {
                if self.web_available != Some(true) {
                    return None;
                }
                let (width, height) = if self.web_custom_size {
                    (self.web_width, self.web_height)
                } else {
                    (0, 0)
                };
                CaptureRequest {
                    video: Some(VideoChoice::Browser {
                        url: self.web_url.trim().to_owned(),
                        width,
                        height,
                        transparent: self.web_transparent,
                    }),
                    audio: self.audio.clone(),
                    title,
                }
            }
            AddTab::Stream => CaptureRequest {
                video: Some(VideoChoice::Url(self.url.trim().to_owned())),
                audio: self.audio.clone(),
                title,
            },
            AddTab::Ndi if self.selected.is_none() => CaptureRequest {
                video: Some(VideoChoice::NdiSource {
                    name: self.ndi_name.trim().to_owned(),
                    address: self.ndi_addr.trim().to_owned(),
                    quality: self.ndi_quality,
                }),
                audio: self.audio.clone(),
                title,
            },
            AddTab::Blackmagic
                if !self.card_mode.is_empty() || !self.card_connection.is_empty() =>
            {
                CaptureRequest {
                    video: Some(VideoChoice::Blackmagic {
                        key: self.selected.clone()?,
                        mode: self.card_mode.clone(),
                        connection: self.card_connection.clone(),
                    }),
                    audio: self.audio.clone(),
                    title,
                }
            }
            AddTab::Camera => CaptureRequest {
                video: Some(VideoChoice::Camera {
                    key: self.selected.clone()?,
                    setting: self.camera_setting,
                }),
                audio: self.audio.clone(),
                title,
            },
            AddTab::Ndi => CaptureRequest {
                video: Some(VideoChoice::Ndi {
                    key: self.selected.clone()?,
                    quality: self.ndi_quality,
                }),
                audio: self.audio.clone(),
                title,
            },
            AddTab::Blackmagic => CaptureRequest {
                video: Some(VideoChoice::Device(self.selected.clone()?)),
                audio: self.audio.clone(),
                title,
            },
        };
        request.is_valid().then_some(request)
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context, app: &mut SintoniaApp) -> bool {
        self.refresh(app, false);
        let mut open = true;
        let mut keep = true;
        egui::Window::new(
            RichText::new("Adicionar Entrada")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .centered(
            ctx,
            egui::Id::unique("janela-adicionar-entrada"),
            ctx.content_rect().center(),
        )
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([
            860.0,
            (ctx.content_rect().height() - 140.0).clamp(400.0, 560.0),
        ])
        .show(ctx, |ui| {
            egui::Panel::bottom("add_input_footer")
                .frame(egui::Frame::new().inner_margin(FOOTER_MARGIN))
                .show(ui, |ui| self.footer(ui, app, &mut keep));
            egui::Panel::left("add_input_nav")
                .exact_size(200.0)
                .resizable(false)
                .frame(egui::Frame::new().inner_margin(egui::Margin {
                    left: 0,
                    right: 14,
                    top: 4,
                    bottom: 10,
                }))
                .show(ui, |ui| self.nav(ui));
            egui::CentralPanel::default()
                .frame(egui::Frame::new().inner_margin(CONTENT_MARGIN))
                .show(ui, |ui| self.body(ui, app, &mut keep));
        });
        // A janela fica aberta enquanto houver ré-renderização: a lista acompanha
        // dispositivos plugados/desplugados.
        ctx.request_repaint_after(REFRESH_EVERY);
        open && keep
    }

    fn nav(&mut self, ui: &mut Ui) {
        // Janela baixa (1100×650): as 10 abas encolhem para caber, senão a
        // última (Gerador) ficava cortada, sem rolagem.
        let n = AddTab::ALL.len() as f32;
        let gap = ui.spacing().item_spacing.y;
        let row_h = ((ui.available_height() - gap * (n - 1.0)) / n).clamp(26.0, 36.0);
        for tab in AddTab::ALL {
            let selected = self.tab == tab;
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
            let painter = ui.painter_at(rect);
            if selected || response.hovered() {
                painter.rect_filled(rect, CornerRadius::same(7), color::panel_2());
            }
            if selected {
                painter.rect_filled(
                    egui::Rect::from_min_size(rect.min, vec2(2.5, rect.height())),
                    CornerRadius::ZERO,
                    color::program(),
                );
            }
            let c = if selected {
                color::text()
            } else {
                color::text_dim()
            };
            tab.icon().paint(
                &painter,
                egui::Rect::from_center_size(
                    pos2(rect.min.x + 24.0, rect.center().y),
                    vec2(16.0, 16.0),
                ),
                c,
            );
            let font = if selected {
                theme::forte(13.5)
            } else {
                egui::FontId::proportional(13.5)
            };
            paint_fit_text(
                &painter,
                pos2(rect.min.x + 42.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                tab.label(),
                font,
                c,
                rect.width() - 50.0,
            );
            if response.clicked() {
                self.select_tab(tab);
            }
        }
    }

    fn header(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(self.tab.label())
                    .font(theme::titulo(18.0))
                    .color(color::text()),
            );
            ui.add(
                egui::Label::new(RichText::new(self.tab.subtitle()).color(color::text_dim()))
                    .truncate(),
            );
        });
        ui.add_space(10.0);
    }

    fn body(&mut self, ui: &mut Ui, app: &mut SintoniaApp, keep: &mut bool) {
        self.header(ui);
        match self.tab {
            AddTab::Arquivo => {
                ui.label(
                    RichText::new(
                        "Vídeos (MP4, MOV, MKV…), imagens (PNG, JPG…) e áudios (MP3, WAV…). \
                         Você também pode arrastar os arquivos para a janela principal.",
                    )
                    .color(color::text_dim()),
                );
                ui.add_space(14.0);
                if labeled_button(
                    ui,
                    Some(Icon::Folder),
                    "Escolher arquivos…",
                    vec2(200.0, 36.0),
                    Some(color::program()),
                    true,
                )
                .clicked()
                {
                    *keep = false;
                    app.pick_files();
                }
            }
            AddTab::Gerador => {
                ui.label(
                    RichText::new(
                        "Útil para testar a transmissão, alinhar cores e conferir o nível de áudio \
                         (o tom de 1 kHz sai a −20 dBFS).",
                    )
                    .color(color::text_dim()),
                );
                ui.add_space(12.0);
                radio_value(
                    ui,
                    &mut self.generator,
                    Generator::BarsAndTone,
                    "Barras de cor + tom de 1 kHz",
                );
                radio_value(ui, &mut self.generator, Generator::Bars, "Só barras de cor");
                radio_value(ui, &mut self.generator, Generator::Tone, "Só tom de 1 kHz");
                ui.add_space(14.0);
                self.title_row(ui, "Gerador");
            }
            AddTab::Stream => self.stream_tab(ui, app),
            AddTab::Navegador => self.browser_tab(ui, app),
            AddTab::Tela => {
                let intro = if PICK_MONITOR {
                    "Mostra um monitor do computador inteiro: apresentação, navegador, \
                     planilha ou outro programa. Para não ver o Sintonia dentro dele, \
                     capture um monitor onde o programa não esteja."
                } else {
                    "Mostra a área de trabalho inteira, com todos os monitores: \
                     apresentação, navegador, planilha ou outro programa. Se a janela do \
                     Sintonia estiver visível, ela também aparece na imagem."
                };
                ui.label(RichText::new(intro).color(color::text_dim()));
                ui.add_space(12.0);
                if !PICK_MONITOR {
                    self.screen_monitor = 0;
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            vec2(70.0, 24.0),
                            egui::Label::new(RichText::new("Monitor").color(color::text_dim())),
                        );
                        ui.label("Todos");
                        ui.label(
                            RichText::new("(neste sistema não dá para escolher um só)")
                                .small()
                                .color(color::text_faint()),
                        );
                    });
                }
                if PICK_MONITOR {
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            vec2(70.0, 24.0),
                            egui::Label::new(RichText::new("Monitor").color(color::text_dim())),
                        );
                        for m in 0..4u32 {
                            let on = self.screen_monitor == m;
                            if crate::widgets::labeled_button(
                                ui,
                                Some(Icon::Monitor),
                                &(m + 1).to_string(),
                                vec2(64.0, 30.0),
                                on.then(color::info),
                                true,
                            )
                            .clicked()
                            {
                                self.screen_monitor = m;
                            }
                        }
                    });
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(76.0);
                    crate::widgets::checkbox(
                        ui,
                        &mut self.screen_cursor,
                        "Mostrar o ponteiro do mouse",
                    );
                });
                ui.add_space(14.0);
                let default = if PICK_MONITOR {
                    format!("Tela {}", self.screen_monitor + 1)
                } else {
                    "Tela do computador".to_owned()
                };
                self.title_row(ui, &default);
            }
            AddTab::Titulo => self.title_tab(ui, app, keep),
            AddTab::Camera | AddTab::Blackmagic | AddTab::Ndi | AddTab::Audio => {
                // NDI: a descoberta pode demorar ou "dormir"; ao abrir a aba sem
                // nenhuma fonte, procura de novo uma vez.
                if self.tab == AddTab::Ndi
                    && !self.ndi_kicked
                    && app.engine.devices_ready()
                    && !self
                        .devices
                        .iter()
                        .any(|d| d.category == DeviceCategory::Ndi)
                {
                    self.ndi_kicked = true;
                    app.engine.refresh_devices();
                    self.refreshed = None;
                }
                self.device_list(ui, app);
                let top = ui.cursor().top();
                self.below_device_list(ui, app);
                // Mudou o que vai embaixo (escolheu uma câmera, digitou um NDI):
                // refaz o quadro com a lista na altura certa, sem mostrar a
                // janela maior por um instante.
                let below = ui.cursor().top() - top;
                if (below - self.below_list).abs() > 0.5 {
                    self.below_list = below;
                    ui.ctx().request_discard("altura da lista de dispositivos");
                }
            }
        }
    }

    /// O que vem embaixo da lista de dispositivos: NDI digitado, título,
    /// formato da placa/câmera, qualidade do NDI e áudio.
    fn below_device_list(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        let manual_ndi = self.tab == AddTab::Ndi
            && self.selected.is_none()
            && (!self.ndi_name.trim().is_empty() || !self.ndi_addr.trim().is_empty());
        if self.tab == AddTab::Ndi {
            ui.add_space(10.0);
            self.ndi_manual(ui);
        }
        if manual_ndi {
            ui.add_space(8.0);
            let hint = if self.ndi_name.trim().is_empty() {
                self.ndi_addr.trim().to_owned()
            } else {
                self.ndi_name.trim().to_owned()
            };
            self.title_row(ui, &hint);
            ui.add_space(6.0);
            self.ndi_quality_row(ui);
            ui.add_space(6.0);
            self.audio_row(ui, app);
        } else if self.selected.is_some() {
            ui.add_space(12.0);
            let hint = self
                .selected_device()
                .map(|d| d.name.clone())
                .unwrap_or_default();
            self.title_row(ui, &hint);
            if self.tab == AddTab::Blackmagic {
                ui.add_space(6.0);
                self.card_format_row(ui);
            }
            if self.tab == AddTab::Ndi {
                ui.add_space(6.0);
                self.ndi_quality_row(ui);
            }
            if self.tab == AddTab::Camera {
                ui.add_space(6.0);
                let modes = self
                    .devices
                    .iter()
                    .find(|d| self.selected.as_ref() == Some(&d.key))
                    .map_or(&[][..], |d| d.modes.as_slice());
                super::camera_format::picker(
                    ui,
                    "adicionar-camera",
                    modes,
                    &mut self.camera_setting,
                    &app.engine.format(),
                );
            }
            if self.tab != AddTab::Audio {
                ui.add_space(6.0);
                self.audio_row(ui, app);
            }
        }
    }

    /// Blackmagic: formato do sinal e conexão. No automático a placa detecta;
    /// Intensity Pro e placas antigas precisam do formato igual ao da câmera.
    fn card_format_row(&mut self, ui: &mut Ui) {
        use sintonia_engine::core::capture::{
            BLACKMAGIC_CONNECTIONS, BLACKMAGIC_MODES, blackmagic_label,
        };
        ui.horizontal(|ui| {
            ui.add_sized(
                vec2(110.0, 22.0),
                egui::Label::new(RichText::new("Formato do sinal").color(color::text_dim())),
            );
            egui::ComboBox::from_id_salt("blackmagic-modo")
                .width(220.0)
                .selected_text(blackmagic_label(BLACKMAGIC_MODES, &self.card_mode))
                .show_ui(ui, |ui| {
                    for (nick, label) in BLACKMAGIC_MODES {
                        ui.selectable_value(&mut self.card_mode, (*nick).to_owned(), *label);
                    }
                })
                .response
                .on_hover_text(
                    "Intensity Pro e placas antigas não detectam o formato: escolha o mesmo \
                     da câmera (ex.: 1080i 59,94)",
                );
            ui.add_space(12.0);
            ui.label(RichText::new("Conexão").color(color::text_dim()));
            egui::ComboBox::from_id_salt("blackmagic-conexao")
                .width(130.0)
                .selected_text(blackmagic_label(
                    BLACKMAGIC_CONNECTIONS,
                    &self.card_connection,
                ))
                .show_ui(ui, |ui| {
                    for (nick, label) in BLACKMAGIC_CONNECTIONS {
                        ui.selectable_value(&mut self.card_connection, (*nick).to_owned(), *label);
                    }
                });
        });
    }

    fn selected_device(&self) -> Option<&CaptureDevice> {
        let key = self.selected.as_ref()?;
        self.devices.iter().find(|d| &d.key == key)
    }

    fn device_list(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        let Some(category) = self.tab.category() else {
            return;
        };
        let devices: Vec<CaptureDevice> = self
            .devices
            .iter()
            .filter(|d| d.category == category)
            .cloned()
            .collect();
        ui.horizontal(|ui| {
            super::section(ui, "DISPOSITIVOS");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if labeled_button(
                    ui,
                    Some(Icon::Refresh),
                    "Atualizar",
                    vec2(108.0, 26.0),
                    None,
                    true,
                )
                .on_hover_text(
                    "Procurar de novo (reinicia a busca de câmeras, placas e fontes NDI)",
                )
                .clicked()
                {
                    app.engine.refresh_devices();
                    self.refreshed = None;
                }
            });
        });
        ui.add_space(4.0);
        // Embaixo da lista vem o que foi medido no quadro anterior.
        let list_h = (ui.available_height() - self.below_list - 4.0).max(90.0);
        egui::Frame::new()
            .fill(color::bg())
            .stroke(egui::Stroke::new(1.0, color::border()))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .max_height(list_h - 14.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if devices.is_empty() {
                            ui.add_space(10.0);
                            let text = if app.engine.devices_ready() {
                                self.tab.empty_hint()
                            } else {
                                "Procurando dispositivos…"
                            };
                            ui.add(
                                egui::Label::new(RichText::new(text).color(color::text_dim()))
                                    .wrap(),
                            );
                            return;
                        }
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for device in &devices {
                            if self.device_row(ui, device) {
                                self.select_device(device);
                            }
                        }
                    });
            });
    }

    /// Linha da lista: ícone, nome e API. Devolve `true` se foi clicada.
    fn device_row(&self, ui: &mut Ui, device: &CaptureDevice) -> bool {
        let selected = self.selected.as_ref() == Some(&device.key);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
        let painter = ui.painter_at(rect);
        if selected {
            painter.rect_filled(
                rect,
                CornerRadius::same(6),
                color::program().gamma_multiply(0.22),
            );
            painter.rect_stroke(
                rect,
                CornerRadius::same(6),
                egui::Stroke::new(1.2, color::program()),
                egui::StrokeKind::Inside,
            );
        } else if response.hovered() {
            painter.rect_filled(rect, CornerRadius::same(6), color::panel_2());
        }
        kind_icon(device.category.input_kind()).paint(
            &painter,
            egui::Rect::from_center_size(
                pos2(rect.min.x + 20.0, rect.center().y),
                vec2(16.0, 16.0),
            ),
            if selected {
                color::text()
            } else {
                color::text_dim()
            },
        );
        let api_galley = painter.layout_no_wrap(
            device.api.clone(),
            egui::FontId::proportional(11.5),
            color::text_faint(),
        );
        let api_w = api_galley.size().x;
        painter.galley(
            pos2(
                rect.max.x - 12.0 - api_w,
                rect.center().y - api_galley.size().y / 2.0,
            ),
            api_galley,
            color::text_faint(),
        );
        paint_fit_text(
            &painter,
            pos2(rect.min.x + 38.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            device.name.clone(),
            egui::FontId::proportional(13.5),
            color::text(),
            rect.width() - 38.0 - api_w - 28.0,
        );
        response.on_hover_text(device.describe()).clicked()
    }

    fn title_row(&mut self, ui: &mut Ui, hint: &str) {
        ui.horizontal(|ui| {
            ui.add_sized(
                vec2(70.0, 24.0),
                egui::Label::new(RichText::new("Nome").color(color::text_dim())),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.title)
                    .hint_text(hint)
                    .desired_width(ui.available_width().min(380.0)),
            );
        });
    }

    /// NDI: qualidade da recepção (dá para trocar depois nas configurações da
    /// entrada).
    fn ndi_quality_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add_sized(
                vec2(70.0, 24.0),
                egui::Label::new(RichText::new("Qualidade").color(color::text_dim())),
            );
            super::ndi_quality_combo(ui, "adicionar-ndi-qualidade", &mut self.ndi_quality);
        });
    }

    /// Escolha do áudio da câmera: embutido, nenhum, um dispositivo ou outra entrada.
    /// NDI que não aparece na lista: nome da fonte e/ou IP:porta.
    fn ndi_manual(&mut self, ui: &mut Ui) {
        super::section(ui, "NÃO APARECE? DIGITE A FONTE");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 8.0) / 2.0;
            let name = ui.add(
                egui::TextEdit::singleline(&mut self.ndi_name)
                    .hint_text("MÁQUINA (Fonte)")
                    .desired_width(w),
            );
            let addr = ui.add(
                egui::TextEdit::singleline(&mut self.ndi_addr)
                    .hint_text("IP:porta (opcional), ex.: 192.168.0.20:5961")
                    .font(egui::FontId::monospace(12.5))
                    .desired_width(w),
            );
            if name.changed() || addr.changed() {
                // Digitar uma fonte desfaz a escolha da lista.
                self.selected = None;
                if self.audio == AudioChoice::None {
                    self.audio = AudioChoice::Embedded;
                }
            }
        });
    }

    /// Aba Stream / URL: exemplos, endereço e validação.
    fn stream_tab(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        // Só o endereço: o tipo (SRT, RTMP, RTSP, HLS...) é reconhecido sozinho.
        ui.horizontal(|ui| {
            ui.add_sized(
                vec2(70.0, 24.0),
                egui::Label::new(RichText::new("Endereço").color(color::text_dim())),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.url)
                    .hint_text("cole aqui o endereço do stream ou da câmera IP")
                    .font(egui::FontId::monospace(12.5))
                    .desired_width(ui.available_width()),
            );
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(76.0);
            let url = self.url.trim().to_owned();
            if url.is_empty() {
                ui.label(
                    RichText::new("O tipo aparece aqui assim que você colar o endereço.")
                        .small()
                        .color(color::text_faint()),
                );
            } else if let Some(full) = sintonia_engine::core::capture::guess_stream_url(&url) {
                // Sem protocolo, mas dá para adivinhar pela porta.
                let scheme = full.split("://").next().unwrap_or_default().to_uppercase();
                ui.label(
                    RichText::new(format!("Faltou o protocolo. Parece {scheme}:"))
                        .small()
                        .color(color::warning()),
                );
                if ui
                    .small_button(format!("usar {full}"))
                    .on_hover_text("Completa o endereço com o protocolo")
                    .clicked()
                {
                    self.url = full;
                }
            } else {
                match sintonia_engine::core::capture::describe_stream_url(&url) {
                    Ok(kind) => {
                        let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
                        Icon::Check.paint(ui.painter(), r, color::info());
                        ui.label(
                            RichText::new(kind.protocol)
                                .font(crate::theme::forte(12.5))
                                .color(color::info()),
                        );
                        ui.label(RichText::new(kind.detail).small().color(color::text()));
                    }
                    Err(err) => {
                        ui.label(RichText::new(err).small().color(color::warning()));
                    }
                }
            }
        });
        ui.add_space(8.0);
        self.title_row(ui, "nome da entrada");
        ui.add_space(6.0);
        self.audio_row(ui, app);
        ui.add_space(10.0);
        ui.label(
            RichText::new(
                "Aceita: SRT (srt://), RTMP/RTMPS (rtmp://), RTSP de câmera IP (rtsp://), HLS \
                 (https://…/index.m3u8), HTTP e UDP/RTP (udp://, rtp://). Para receber do OBS, use \
                 srt://:9000 aqui e, no OBS, envie para srt://IP-deste-PC:9000. Senha e chave do \
                 endereço não aparecem na lista de entradas.",
            )
            .small()
            .color(color::text_dim()),
        );
    }

    /// Aba Navegador: endereço, tamanho, fundo transparente e som da página.
    fn browser_tab(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        let available = *self
            .web_available
            .get_or_insert_with(|| app.engine.browser_available());
        ui.label(
            RichText::new(
                "Abre uma página num navegador embutido, fora da tela: o som da página vai \
                 para o mixer (não sai nas caixas do PC). Para clicar, fazer login, digitar \
                 ou trocar de página, use Interagir (botão direito na entrada).",
            )
            .color(color::text_dim()),
        );
        ui.add_space(12.0);
        if !available {
            ui.horizontal_wrapped(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                Icon::Warning.paint(ui.painter(), r, color::warning());
                ui.label(
                    RichText::new(
                        "O navegador embutido não veio nesta cópia do Sintonia: falta a pasta \
                         \"navegador\" ao lado do programa. Baixe o pacote completo da versão.",
                    )
                    .color(color::warning()),
                );
            });
            return;
        }
        ui.horizontal(|ui| {
            ui.add_sized(
                vec2(70.0, 24.0),
                egui::Label::new(RichText::new("Endereço").color(color::text_dim())),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.web_url)
                    .hint_text("ex.: youtube.com/watch?v=… ou o link do placar")
                    .font(egui::FontId::monospace(12.5))
                    .desired_width(ui.available_width()),
            );
        });
        ui.add_space(8.0);
        let format = app.engine.format();
        ui.horizontal(|ui| {
            ui.add_sized(
                vec2(70.0, 24.0),
                egui::Label::new(RichText::new("Tamanho").color(color::text_dim())),
            );
            radio_value(
                ui,
                &mut self.web_custom_size,
                false,
                &format!("Do projeto ({}×{})", format.width, format.height),
            );
            ui.add_space(10.0);
            radio_value(ui, &mut self.web_custom_size, true, "Outro");
            ui.add_enabled_ui(self.web_custom_size, |ui| {
                let max = sintonia_engine::core::navegador::MAIOR_LADO;
                ui.add(
                    egui::DragValue::new(&mut self.web_width)
                        .range(16..=max)
                        .suffix(" px"),
                );
                ui.label(RichText::new("×").color(color::text_dim()));
                ui.add(
                    egui::DragValue::new(&mut self.web_height)
                        .range(16..=max)
                        .suffix(" px"),
                );
            });
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(76.0);
            crate::widgets::checkbox(
                ui,
                &mut self.web_transparent,
                "Fundo transparente (página por cima de outra entrada, como overlay)",
            );
        });
        ui.add_space(12.0);
        let hint = sintonia_engine::browser_label(
            &sintonia_engine::core::navegador::completar_url(&self.web_url),
        );
        self.title_row(ui, &hint);
        ui.add_space(6.0);
        self.audio_row(ui, app);
        ui.add_space(10.0);
        ui.label(
            RichText::new(
                "Os logins ficam guardados neste computador (cada entrada Navegador aberta \
                 usa um perfil próprio). Sem endereço, abre uma página em branco.",
            )
            .small()
            .color(color::text_dim()),
        );
    }

    fn audio_row(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        let embedded = matches!(self.tab, AddTab::Stream | AddTab::Navegador)
            || (self.tab == AddTab::Ndi && self.selected.is_none())
            || self
                .selected_device()
                .is_some_and(|d| d.category.has_embedded_audio());
        let mics: Vec<(String, String)> = self
            .devices
            .iter()
            .filter(|d| d.category == DeviceCategory::Audio)
            .map(|d| (d.key.clone(), d.describe()))
            .collect();
        let inputs: Vec<(InputId, String)> = app
            .snapshot
            .inputs
            .iter()
            .filter(|i| i.has_audio && !i.has_video && i.audio_from.is_none())
            .map(|i| (i.id, format!("Entrada {} · {}", i.number, i.title)))
            .collect();
        let label = |choice: &AudioChoice| -> String {
            match choice {
                AudioChoice::None => "Sem áudio".to_owned(),
                AudioChoice::Embedded => match self.tab {
                    AddTab::Ndi => "Áudio do NDI".to_owned(),
                    AddTab::Stream => "Áudio do stream".to_owned(),
                    AddTab::Navegador => "Som da página".to_owned(),
                    _ => "Áudio embutido (SDI/HDMI)".to_owned(),
                },
                AudioChoice::Tone => "Tom de 1 kHz".to_owned(),
                AudioChoice::Device(key) => mics
                    .iter()
                    .find(|(k, _)| k == key)
                    .map_or_else(|| "Dispositivo".to_owned(), |(_, n)| n.clone()),
                AudioChoice::Input(id) => inputs
                    .iter()
                    .find(|(i, _)| i == id)
                    .map_or_else(|| "Entrada".to_owned(), |(_, n)| n.clone()),
            }
        };
        ui.horizontal(|ui| {
            ui.add_sized(
                vec2(70.0, 24.0),
                egui::Label::new(RichText::new("Áudio").color(color::text_dim())),
            );
            let current = label(&self.audio);
            ComboBox::from_id_salt("add_input_audio")
                .width(ui.available_width().min(380.0))
                .selected_text(current)
                .show_ui(ui, |ui| {
                    if embedded {
                        let e = AudioChoice::Embedded;
                        let text = label(&e);
                        ui.selectable_value(&mut self.audio, e, text);
                    }
                    ui.selectable_value(&mut self.audio, AudioChoice::None, "Sem áudio");
                    if !mics.is_empty() {
                        ui.separator();
                        field_label(ui, "Microfone / placa de som");
                        for (key, name) in &mics {
                            ui.selectable_value(
                                &mut self.audio,
                                AudioChoice::Device(key.clone()),
                                name,
                            );
                        }
                    }
                    if !inputs.is_empty() {
                        ui.separator();
                        field_label(ui, "Áudio de uma entrada");
                        for (id, name) in &inputs {
                            ui.selectable_value(&mut self.audio, AudioChoice::Input(*id), name);
                        }
                    }
                });
        });
    }

    /// Aba Título: os modelos do Composer (cada título é uma entrada).
    fn title_tab(&mut self, ui: &mut Ui, app: &mut SintoniaApp, keep: &mut bool) {
        let models = app.engine.overlay_settings().models;
        if self
            .title_model
            .is_none_or(|id| !models.iter().any(|m| m.id == id))
        {
            self.title_model = models.first().map(|m| m.id);
        }
        ui.label(
            RichText::new(
                "Escolha o modelo. O texto de cada título se edita no Editor de título \
                 (botão direito na entrada) e pode vir de uma fonte de dados.",
            )
            .color(color::text_dim()),
        );
        ui.add_space(10.0);
        egui::ScrollArea::vertical()
            .id_salt("modelos-titulo")
            .max_height((ui.available_height() - 60.0).max(120.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if models.is_empty() {
                    ui.label(
                        RichText::new("Nenhum modelo: crie um no Composer.")
                            .color(color::text_dim()),
                    );
                }
                for m in &models {
                    let selected = self.title_model == Some(m.id);
                    let row = crate::overlay::list_row(
                        ui,
                        selected,
                        Some(Icon::TextT),
                        &m.name,
                        &m.group,
                        false,
                    );
                    if row.clicked() {
                        self.title_model = Some(m.id);
                    }
                    if row.double_clicked() {
                        self.add_title(app, keep);
                    }
                }
            });
        ui.add_space(8.0);
        if ui
            .button("Abrir o Composer (criar ou editar modelos)…")
            .clicked()
        {
            *keep = false;
            let model = self.title_model;
            app.open_composer(model);
        }
    }

    fn add_title(&mut self, app: &mut SintoniaApp, keep: &mut bool) {
        let Some(model) = self.title_model else {
            return;
        };
        match app.engine.add_title_input(model) {
            Ok(id) => {
                *keep = false;
                app.open_title_editor(id);
            }
            Err(e) => app.toasts.error(format!("Título: {e}")),
        }
    }

    fn footer(&mut self, ui: &mut Ui, app: &mut SintoniaApp, keep: &mut bool) {
        ui.horizontal(|ui| {
            let pending = app.engine.capture_pending();
            let hint = if pending > 0 {
                format!(
                    "Abrindo {}…",
                    crate::widgets::plural(pending, "entrada", "entradas")
                )
            } else {
                match self.tab {
                    AddTab::Arquivo => "Atalho: Ctrl+O abre a escolha de arquivos.".to_owned(),
                    AddTab::Titulo => {
                        "Depois coloque o título numa camada pelos botões 1–4 da caixa dele."
                            .to_owned()
                    }
                    AddTab::Navegador => "A página aparece na lista assim que carregar.".to_owned(),
                    _ => "A entrada aparece na lista assim que o sinal chegar.".to_owned(),
                }
            };
            ui.label(RichText::new(hint).color(color::text_dim()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.tab == AddTab::Titulo {
                    let add = ui.add_enabled_ui(self.title_model.is_some(), |ui| {
                        primary_button(ui, "Adicionar")
                            .on_disabled_hover_text(self.missing_reason())
                    });
                    if add.inner.clicked() {
                        self.add_title(app, keep);
                    }
                    if secondary_button(ui, "Cancelar").clicked() {
                        *keep = false;
                    }
                    return;
                }
                let request = self.request();
                let reason = self.missing_reason();
                let add = ui.add_enabled_ui(request.is_some(), |ui| {
                    primary_button(ui, "Adicionar").on_disabled_hover_text(reason)
                });
                if add.inner.clicked()
                    && let Some(request) = request
                {
                    match app.engine.request_capture_input(&request) {
                        Ok(()) => *keep = false,
                        Err(e) => app.toasts.error(format!("Adicionar entrada: {e}")),
                    }
                }
                if secondary_button(ui, "Cancelar").clicked() {
                    *keep = false;
                }
            });
        });
    }
}
