//! The "download model" row of the settings window.

use super::form::Form;
use super::{button, toast};
use crate::{models, parakeet, qwen};
use adw::prelude::*;
use libadwaita as adw;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{self, TryRecvError};
use std::time::Duration;

enum Msg {
    Progress(u64, u64),
    Done(Result<(), String>),
}

/// Download row for the model files of the selected speech engine.
pub struct Downloads {
    form: Rc<Form>,
    toasts: adw::ToastOverlay,
    pub row: adw::ActionRow,
    button: gtk::Button,
    /// "Use existing copy": points the model to a folder where another program already has it
    shared: gtk::Button,
    shared_dir: RefCell<Option<std::path::PathBuf>>,
    progress: gtk::ProgressBar,
    active: Cell<bool>,
}

impl Downloads {
    pub fn new(form: &Rc<Form>, toasts: &adw::ToastOverlay) -> Rc<Self> {
        let d = Rc::new(Self {
            form: form.clone(),
            toasts: toasts.clone(),
            row: adw::ActionRow::builder().build(),
            button: button("Download"),
            shared: button("Use existing copy"),
            shared_dir: RefCell::default(),
            progress: gtk::ProgressBar::builder().valign(gtk::Align::Center).width_request(140).visible(false).build(),
            active: Cell::new(false),
        });
        d.row.add_suffix(&d.progress);
        d.row.add_suffix(&d.shared);
        d.row.add_suffix(&d.button);
        d.row.set_subtitle_lines(0);
        let me = d.clone();
        d.button.connect_clicked(move |_| me.start());
        let me = d.clone();
        d.shared.connect_clicked(move |_| {
            let dir = me.shared_dir.borrow().clone();
            if let Some(dir) = dir {
                me.form.set_model_dir(&dir.display().to_string()); // the change handler of the row saves and refreshes
            }
        });
        d.update();
        d
    }

    /// Shows whether the selected engine's files are there; also refreshes the size hints of the model rows.
    pub fn update(&self) {
        let cfg = self.form.snapshot();
        let own_server = cfg.stt_engine == "qwen" && !cfg.qwen.server_path.trim().is_empty();
        let missing_server = own_server && !std::path::Path::new(cfg.qwen.server_path.trim()).is_file();
        let (ready, what) = match cfg.stt_engine.as_str() {
            "qwen" => (qwen::ready(&cfg), "Qwen runtime and model"),
            "parakeet" => (parakeet::model_ready(&cfg.selected_model_dir(), &cfg.parakeet.model), "Parakeet model files"),
            _ => (models::is_downloaded(&cfg.selected_model_dir(), &cfg.model), "Selected model"),
        };
        self.form.refresh(&cfg);
        // A wrong own server path cannot be fixed by downloading: say so instead of offering a download that does nothing.
        self.button.set_sensitive(!ready && !missing_server && !self.active.get());
        // A complete copy that another program already has: offer it instead of a second download.
        // Not during a download: it would go on into the old folder.
        let offer_shared = !ready && !self.active.get() && cfg.stt_engine == "parakeet";
        let shared = if offer_shared { parakeet::find_shared(&cfg.parakeet.model) } else { None };
        self.shared.set_visible(shared.is_some());
        *self.shared_dir.borrow_mut() = shared;
        self.row.set_title(what);
        self.row.set_subtitle(&if missing_server {
            format!("llama-server not found at {} - fix the path above", cfg.qwen.server_path.trim())
        } else if ready {
            format!("Ready in {}", cfg.selected_model_dir().display())
        } else if self.shared_dir.borrow().is_some() {
            "Not downloaded yet. The personal assistant already has this model: you can use its copy".to_string()
        } else {
            format!("Not downloaded yet. The model files go to {}", cfg.selected_model_dir().display())
        });
    }

    fn start(self: &Rc<Self>) {
        let cfg = self.form.snapshot();
        self.active.set(true);
        self.progress.set_visible(true);
        self.progress.set_fraction(0.0);
        self.update();
        let (tx, rx) = mpsc::channel::<Msg>();
        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let report = move |done, total| {
                let _ = progress_tx.send(Msg::Progress(done, total));
            };
            let dir = cfg.selected_model_dir();
            let result = match cfg.stt_engine.as_str() {
                "qwen" => qwen::download_all(&cfg, report),
                "parakeet" => parakeet::download(&dir, &cfg.parakeet.model, report),
                _ => models::download(&dir, &cfg.model, report).map(|_| ()),
            };
            let _ = tx.send(Msg::Done(result.map_err(|e| format!("{e:#}"))));
        });
        let me = self.clone();
        gtk::glib::timeout_add_local(Duration::from_millis(100), move || {
            let mut finished = None;
            loop {
                match rx.try_recv() {
                    Ok(Msg::Progress(done, total)) if total > 0 => me.progress.set_fraction(done as f64 / total as f64),
                    Ok(Msg::Progress(..)) => me.progress.pulse(),
                    Ok(Msg::Done(result)) => finished = Some(result),
                    Err(TryRecvError::Empty) => break,
                    // The worker is gone without a result (it panicked): never leave the button disabled.
                    Err(TryRecvError::Disconnected) => {
                        finished.get_or_insert(Err("the download thread stopped unexpectedly".to_string()));
                        break;
                    }
                }
            }
            let Some(result) = finished else { return gtk::glib::ControlFlow::Continue };
            me.active.set(false);
            me.progress.set_visible(false);
            me.update();
            toast(
                &me.toasts,
                &match result {
                    Ok(()) => "Download finished".to_string(),
                    Err(e) => format!("Download failed: {e}"),
                },
            );
            gtk::glib::ControlFlow::Break
        });
    }
}
