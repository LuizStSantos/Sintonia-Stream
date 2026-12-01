//! Janelas de configuração.

mod general;
mod recording;
mod stream;

use crate::app::SintoniaApp;

pub(crate) use general::GeneralDialog;
pub(crate) use recording::RecordingDialog;
pub(crate) use stream::StreamDialog;

/// Janelas abertas (cada uma guarda um rascunho editável das configurações).
#[derive(Default)]
pub(crate) struct Dialogs {
    pub stream: Option<StreamDialog>,
    pub recording: Option<RecordingDialog>,
    pub general: Option<GeneralDialog>,
    pub about: bool,
    pub shortcuts: bool,
}

impl SintoniaApp {
    pub(crate) fn open_stream_dialog(&mut self) {
        self.dialogs.stream = Some(StreamDialog::new(self.engine.settings().stream));
    }

    pub(crate) fn open_recording_dialog(&mut self) {
        self.dialogs.recording = Some(RecordingDialog::new(self.engine.settings().recording));
    }

    pub(crate) fn open_general_dialog(&mut self) {
        self.dialogs.general = Some(GeneralDialog::new(&self.engine.settings()));
    }

    pub(crate) fn show_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(mut d) = self.dialogs.stream.take()
            && d.show(ctx, self)
        {
            self.dialogs.stream = Some(d);
        }
        if let Some(mut d) = self.dialogs.recording.take()
            && d.show(ctx, self)
        {
            self.dialogs.recording = Some(d);
        }
        if let Some(mut d) = self.dialogs.general.take()
            && d.show(ctx, self)
        {
            self.dialogs.general = Some(d);
        }
        general::about_window(ctx, &mut self.dialogs.about, self.engine.diagnostics());
        general::shortcuts_window(ctx, &mut self.dialogs.shortcuts);
    }
}
