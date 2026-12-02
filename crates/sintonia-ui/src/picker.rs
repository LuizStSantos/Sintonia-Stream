//! Janelas de escolha de arquivos/pastas do sistema, fora da thread da interface.
//!
//! O diálogo do sistema é modal: aberto na thread da UI, ele congelava o Preview,
//! o Output e os medidores enquanto o operador escolhia o arquivo. Aqui ele roda
//! numa thread própria e a interface recolhe o resultado a cada quadro.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Um pedido de escolha em andamento (no máximo um por vez).
#[derive(Default)]
pub(crate) struct Picker {
    rx: Option<Receiver<Vec<PathBuf>>>,
}

impl Picker {
    /// Já existe uma janela de escolha aberta.
    pub(crate) fn busy(&self) -> bool {
        self.rx.is_some()
    }

    /// Escolha de vídeos, imagens e áudios.
    pub(crate) fn pick_media_files(&mut self, ctx: &egui::Context) {
        self.spawn(ctx, || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title("Adicionar Entrada")
                .add_filter("Vídeo, imagem e áudio", crate::platform::MEDIA_EXTENSIONS)
                .add_filter("Todos os arquivos", &["*"]);
            pollster::block_on(dialog.pick_files())
                .map(|files| files.iter().map(|f| f.path().to_path_buf()).collect())
                .unwrap_or_default()
        });
    }

    /// Escolha de uma imagem (camadas de imagem do Composer).
    pub(crate) fn pick_image(&mut self, ctx: &egui::Context) {
        self.spawn(ctx, || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title("Escolher imagem")
                .add_filter("Imagem", &["png", "jpg", "jpeg"])
                .add_filter("Todos os arquivos", &["*"]);
            pollster::block_on(dialog.pick_file())
                .map(|f| vec![f.path().to_path_buf()])
                .unwrap_or_default()
        });
    }

    /// Escolha de uma pasta.
    pub(crate) fn pick_folder(&mut self, ctx: &egui::Context, title: &str, start: &Path) {
        let title = title.to_owned();
        let start = start.to_path_buf();
        self.spawn(ctx, move || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title(title)
                .set_directory(start);
            pollster::block_on(dialog.pick_folder())
                .map(|f| vec![f.path().to_path_buf()])
                .unwrap_or_default()
        });
    }

    fn spawn(&mut self, ctx: &egui::Context, job: impl FnOnce() -> Vec<PathBuf> + Send + 'static) {
        if self.busy() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("sintonia-escolher-arquivo".into())
            .spawn(move || {
                let _ = tx.send(job());
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.rx = Some(rx),
            Err(e) => tracing::warn!("não foi possível abrir a janela de arquivos: {e}"),
        }
    }

    /// Resultado, quando a janela fechar (lista vazia = cancelado).
    pub(crate) fn take(&mut self) -> Option<Vec<PathBuf>> {
        let rx = self.rx.as_ref()?;
        match rx.try_recv() {
            Ok(paths) => {
                self.rx = None;
                Some(paths)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.rx = None;
                Some(Vec::new())
            }
        }
    }
}
