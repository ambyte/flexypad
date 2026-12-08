//! Regions of the window rendered as separate cached views: the tab strip and the sidebar.
//!
//! The window is redrawn whenever the active editor notifies, twice a second while the caret
//! blinks. A cached region reuses its last frame until the data it shows changes, so its
//! cost does not grow with the number of open tabs.
//!
//! A region renders only from a snapshot of that data. After every notification of the root
//! view it takes a new snapshot and re-renders when it differs from the last one. Rendering
//! does not get the root view, so a region cannot show anything the comparison misses.

use std::rc::Rc;

use gpui_kit::*;

use super::FlexyPad;

/// Everything one region shows, copied out of the root view.
pub(super) trait Snapshot: PartialEq + Sized + 'static {
    fn take(app: &FlexyPad, cx: &App) -> Self;

    /// Listeners and handles come from `cx`; the root view itself is not available here.
    fn render(&self, window: &mut Window, cx: &mut Context<FlexyPad>) -> AnyElement;
}

/// A field left out of the snapshot comparison: a handle shared by every snapshot, or a
/// cache derived from the compared fields.
pub(super) struct Unchanged<T>(pub T);

impl<T> PartialEq for Unchanged<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

pub(super) struct Region<S> {
    app: WeakEntity<FlexyPad>,
    /// `None` until the first notification of the root view or the first render.
    snapshot: Option<Rc<S>>,
    _subscription: Subscription,
}

impl<S: Snapshot> Region<S> {
    pub(super) fn new(app: &Entity<FlexyPad>, cx: &mut Context<Self>) -> Self {
        Self {
            app: app.downgrade(),
            snapshot: None,
            _subscription: cx.observe(app, |this, app, cx| {
                let next = S::take(app.read(cx), cx);
                if this.snapshot.as_deref() != Some(&next) {
                    this.snapshot = Some(Rc::new(next));
                    cx.notify();
                }
            }),
        }
    }
}

impl<S: Snapshot> Render for Region<S> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app) = self.app.upgrade() else {
            return Empty.into_any_element();
        };
        let snapshot = match &self.snapshot {
            Some(snapshot) => snapshot.clone(),
            None => {
                let snapshot = Rc::new(S::take(app.read(cx), cx));
                self.snapshot = Some(snapshot.clone());
                snapshot
            }
        };
        app.update(cx, |_, cx| snapshot.render(window, cx))
    }
}
