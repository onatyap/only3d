//! The window's side of updates (`only3d_studio::update` does the work). When a newer only3d is
//! out, a chip in the status bar says so; clicking it shows what's new with Update now, Release
//! notes and Skip this version. Once it's installed the chip offers Restart. Nothing pops up on
//! its own. Preferences turns the daily check off.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use only3d_studio::update::{self, Release};

/// What the status bar says about updates.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// A newer version is out.
    Newer(Release),
    /// A newer version is installed: restart to use it.
    Restart(String),
}

#[derive(Default)]
pub struct UpdateUi {
    pub news: Option<News>,
    /// The panel under the chip is open.
    pub open: bool,
    /// Downloading and installing.
    pub busy: bool,
    /// The last install's error, shown in the panel.
    pub error: Option<String>,
    /// Set by the background check when its answer is in.
    fresh: Arc<AtomicBool>,
    last_read: Option<std::time::Instant>,
}

impl UpdateUi {
    /// Start: read what is known, and ask GitHub in the background when the last check is a day
    /// old (and checking is on).
    pub fn start(ctx: &eframe::egui::Context, checking: bool) -> Self {
        update::set_checking(checking);
        let mut u = UpdateUi::default();
        u.read();
        let (fresh, ctx) = (u.fresh.clone(), ctx.clone());
        update::refresh_in_background(move |_| {
            fresh.store(true, Ordering::Relaxed);
            ctx.request_repaint();
        });
        u
    }

    /// Re-read the shared state: after the background check, and every few minutes (another
    /// window or an agent may have checked or installed).
    pub fn poll(&mut self) {
        // `start` reads first; a window that never started (tests, the demo) keeps what it has
        let due = self.last_read.is_some_and(|t| t.elapsed() > std::time::Duration::from_secs(300));
        if self.fresh.swap(false, Ordering::Relaxed) || (due && !self.busy) {
            self.read();
        }
    }

    fn read(&mut self) {
        self.last_read = Some(std::time::Instant::now());
        self.news = match update::waiting_restart() {
            Some(v) => Some(News::Restart(v)),
            None => update::to_show().map(News::Newer),
        };
    }

    /// The chip's words.
    pub fn chip(&self) -> Option<String> {
        Some(match self.news.as_ref()? {
            _ if self.busy => "Updating only3d…".to_string(),
            News::Newer(r) => format!("only3d {} is out", r.version),
            News::Restart(v) => format!("Restart for only3d {v}"),
        })
    }

    pub fn skip(&mut self) {
        if let Some(News::Newer(r)) = &self.news {
            update::skip(&r.version);
        }
        self.news = None;
        self.open = false;
    }

    /// After `update` with install: true.
    pub fn installed(&mut self, restart: bool) {
        self.busy = false;
        self.error = None;
        self.read();
        self.open = restart;
    }
}
