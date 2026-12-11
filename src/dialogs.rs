// File dialogs on a worker thread (R261): the window keeps drawing and the queue keeps moving while one is open. Included in app.rs.

/// A dialog that is open: where its answer arrives, and what to do with the chosen path.
struct Dlg {
    rx: Receiver<Option<std::path::PathBuf>>,
    then: Box<dyn FnOnce(&mut App, &egui::Context, std::path::PathBuf)>,
}

impl App {
    /// Shows the dialog built by `ask` (it runs on its own thread) and runs `then` on the UI thread with the chosen path.
    /// Cancel does nothing. One dialog at a time. `then` runs later: it must not rely on what the screen showed at the click.
    fn dialog_open(&mut self, ctx: &egui::Context, ask: impl FnOnce() -> Option<std::path::PathBuf> + Send + 'static, then: impl FnOnce(&mut App, &egui::Context, std::path::PathBuf) + 'static) {
        if self.dlg.is_some() {
            self.say("A file dialog is already open");
            return;
        }
        let (tx, rx) = channel();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(ask());
            rp(&wake);
        });
        self.dlg = Some(Dlg { rx, then: Box::new(then) });
    }

    /// Once per frame: the answer of the open dialog.
    fn dialog_poll(&mut self, ctx: &egui::Context) {
        let Some(d) = self.dlg.take() else { return };
        match d.rx.try_recv() {
            Ok(Some(p)) => (d.then)(self, ctx, p),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.dlg = Some(d);
                rp_after(ctx, Duration::from_millis(500)); // safety net only: the worker wakes the UI
            }
            _ => {} // cancelled
        }
    }
}
