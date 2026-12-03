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

    /// Every frame: an install that just finished in this process (the panel's Update now, or an
    /// agent's `update`), which opens the panel on Restart; otherwise re-read the shared state
    /// after the background check, and every few minutes (another window may have checked or
    /// installed).
    pub fn poll(&mut self) -> Option<update::Installed> {
        if let Some(done) = update::take_installed() {
            self.busy = false;
            self.error = None;
            self.read();
            // what it installed, even if the shared state couldn't be written
            if done.restart {
                self.news = Some(News::Restart(done.version.clone()));
            }
            // the user asked for it (here or through an agent): say what's next
            self.open = done.restart;
            return Some(done);
        }
        // `start` reads first; a window that never started (tests, the demo) keeps what it has
        let due = self.last_read.is_some_and(|t| t.elapsed() > std::time::Duration::from_secs(300));
        if self.fresh.swap(false, Ordering::Relaxed) || (due && !self.busy) {
            self.read();
        }
        None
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
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An install finished in this process (an agent's `update` through the window): the next
    /// frame takes it, shows Restart and opens the panel; the Windows installer's asks to close.
    #[test]
    fn an_install_from_anywhere_reaches_the_window() {
        let mut u = UpdateUi { busy: true, ..Default::default() };
        assert!(u.poll().is_none());
        update::announce(&update::Installed { version: "9.9.9".into(), message: String::new(), restart: true, quit: false });
        let done = u.poll().expect("the install");
        assert!(done.restart && !done.quit);
        assert_eq!(u.news, Some(News::Restart("9.9.9".into())));
        assert!(u.open && !u.busy);
        assert_eq!(u.chip().as_deref(), Some("Restart for only3d 9.9.9"));
        assert!(u.poll().is_none(), "taken once");
    }
}
