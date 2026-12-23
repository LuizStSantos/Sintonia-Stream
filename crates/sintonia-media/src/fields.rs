//! O segundo campo dos quadros entrelaçados que vão para a placa.
//!
//! O quadro entrelaçado (1080i) chega inteiro e sai primeiro mostrando um
//! campo; meio quadro depois, este temporizador publica o mesmo quadro (os
//! mesmos bytes, sem cópia) mostrando o outro — o ritmo de campos que o
//! `deinterlace` daria. Ao vivo os dois campos desentrelaçados chegavam
//! juntos e o mixer quase só via o segundo; aqui cada um tem o seu tempo.
//!
//! Uma thread por entrada, criada no primeiro quadro entrelaçado (entradas
//! progressivas nunca criam). Um campo esperando por vez: o quadro seguinte
//! troca o que está esperando, e o campo não passa por cima de um quadro mais
//! novo ([`FrameSlot::publish_after`](sintonia_core::FrameSlot::publish_after)).

use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use sintonia_core::VideoFrame;
use sintonia_core::source_yuv::SourceYuv;
use sintonia_mixer::SourceHandle;

use crate::branch::for_gpu;

/// Publica o segundo campo de cada quadro entrelaçado na hora dele.
pub(crate) struct SecondField {
    handle: SourceHandle,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// Criar a thread falhou: segue só com o primeiro campo.
    failed: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

#[derive(Default)]
struct State {
    pending: Option<Pending>,
    closed: bool,
}

struct Pending {
    at: Instant,
    /// O quadro, já mostrando o segundo campo.
    source: SourceYuv,
    /// A contagem do quadro com o primeiro campo: mudou, o campo é velho.
    seq: u64,
}

impl SecondField {
    pub(crate) fn new(handle: SourceHandle) -> Self {
        Self {
            handle,
            shared: Arc::default(),
            thread: None,
            failed: false,
        }
    }

    /// Publica `source` (já mostrando o segundo campo) `after` a partir de
    /// agora, se até lá ninguém publicou depois da contagem `seq`.
    pub(crate) fn schedule(&mut self, seq: u64, source: SourceYuv, after: Duration) {
        if !self.start() {
            return;
        }
        let mut state = self.shared.state.lock();
        state.pending = Some(Pending {
            at: Instant::now() + after,
            source,
            seq,
        });
        drop(state);
        self.shared.wake.notify_one();
    }

    /// Quadro progressivo: esquece o campo que esperava (se houver).
    pub(crate) fn cancel(&self) {
        self.shared.state.lock().pending = None;
    }

    fn start(&mut self) -> bool {
        if self.thread.is_some() {
            return true;
        }
        if self.failed {
            return false;
        }
        let shared = Arc::clone(&self.shared);
        let handle = self.handle.clone();
        match std::thread::Builder::new()
            .name("sintonia-campos".to_owned())
            .spawn(move || run(&shared, &handle))
        {
            Ok(thread) => {
                self.thread = Some(thread);
                true
            }
            Err(e) => {
                tracing::warn!("sem a thread do segundo campo ({e}): mostra um campo por quadro");
                self.failed = true;
                false
            }
        }
    }
}

impl Drop for SecondField {
    /// Avisa a thread e não espera por ela (pode estar no meio de uma
    /// publicação, que é rápida; quem solta o `appsink` não fica preso).
    fn drop(&mut self) {
        self.shared.state.lock().closed = true;
        self.shared.wake.notify_one();
    }
}

fn run(shared: &Shared, handle: &SourceHandle) {
    loop {
        let mut state = shared.state.lock();
        let due = loop {
            if state.closed {
                return;
            }
            match state.pending.as_ref().map(|p| p.at) {
                None => shared.wake.wait(&mut state),
                Some(at) if Instant::now() >= at => break state.pending.take(),
                Some(at) => {
                    shared.wake.wait_until(&mut state, at);
                }
            }
        };
        drop(state);
        // Alguém no processador quer o RGBA: o próximo quadro já vai pelo
        // ramo que desentrelaça ali; este campo ficaria para converter aqui.
        if let Some(p) = due.filter(|_| for_gpu(handle)) {
            let frame = handle.look.main_frame(VideoFrame::from_yuv(p.source), true);
            handle.video.publish_after(p.seq, frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sintonia_core::YuvMatrix;
    use sintonia_core::frame::SharedBytes;
    use sintonia_core::source_yuv::{Field, Fit, SourceLayout, SourcePlane, YuvRange};
    use std::sync::atomic::Ordering;

    fn interlaced(field: Field) -> SourceYuv {
        let bytes: SharedBytes = Arc::new(vec![128u8; 4 * 4 * 2]);
        SourceYuv::new(
            SourceLayout::Uyvy,
            (4, 4),
            YuvMatrix::Bt709,
            YuvRange::Limited,
            vec![SourcePlane {
                offset: 0,
                stride: 8,
            }],
            bytes,
            (4, 4),
            Fit::full((4, 4)),
        )
        .expect("quadro")
        .with_field(Some(field))
    }

    fn wait_for(what: impl Fn() -> bool) -> bool {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            if what() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }

    #[test]
    fn second_field_comes_later_and_never_over_a_newer_frame() {
        let handle = SourceHandle::new();
        handle.on_gpu.store(true, Ordering::Release);
        let mut second = SecondField::new(handle.clone());
        let first = |field| Arc::new(VideoFrame::from_yuv(interlaced(field)));

        // O segundo campo sai depois do primeiro.
        handle.video.publish(first(Field::Top));
        let seq = handle.video.seq();
        second.schedule(seq, interlaced(Field::Bottom), Duration::from_millis(20));
        assert!(
            wait_for(|| handle.video.seq() == seq + 1),
            "o segundo campo não saiu"
        );
        let shown = handle
            .video
            .peek()
            .and_then(|f| f.yuv().and_then(SourceYuv::field));
        assert_eq!(shown, Some(Field::Bottom));

        // Um quadro novo antes da hora: o campo velho não sai.
        let seq = handle.video.seq();
        second.schedule(seq, interlaced(Field::Bottom), Duration::from_millis(30));
        handle.video.publish(first(Field::Top));
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(handle.video.seq(), seq + 1, "o campo velho passou por cima");

        // Progressivo: cancela o que esperava.
        let seq = handle.video.seq();
        second.schedule(seq, interlaced(Field::Bottom), Duration::from_millis(30));
        second.cancel();
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(handle.video.seq(), seq);

        // A thread termina quando o dono some.
        let thread = second.thread.take();
        drop(second);
        let thread = thread.expect("thread criada");
        assert!(wait_for(|| thread.is_finished()), "a thread não terminou");
    }
}
