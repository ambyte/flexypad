//! FlexyPad tab chrome over Dock's own group and split behavior.

use super::super::{FlexyPad, region::Snapshot as _, tab_bar::TabStrip};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{ActiveTheme as _, dock::*};
use gpui_kit::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

pub(super) struct DocumentDockSkin {
    root: WeakEntity<FlexyPad>,
    skin: Rc<DockSkin>,
    chrome: RefCell<HashMap<NodeId, Rc<PaneChrome>>>,
}

struct PaneChrome {
    width: Cell<Pixels>,
    strip: RefCell<Option<TabStrip>>,
}

impl DocumentDockSkin {
    pub(super) fn new(root: WeakEntity<FlexyPad>, skin: Rc<DockSkin>) -> Self {
        Self {
            root,
            skin,
            chrome: RefCell::new(HashMap::new()),
        }
    }
}

impl DockAreaRenderer for DocumentDockSkin {
    fn split_frame(
        &self,
        node: NodeId,
        axis: Axis,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        self.skin.split_frame(node, axis, window, cx)
    }
    fn render_split_handle(
        &self,
        handle: &gpui_kit::base::ResizeHandleContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.skin.render_split_handle(handle, window, cx)
    }
    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(Self::new(self.root.clone(), self.skin.clone()))
    }
}

impl TabGroupRenderer for DocumentDockSkin {
    fn frame(&self, group: &TabGroupContext, _: &mut Window, cx: &mut App) -> Stateful<Div> {
        let node = group.node();
        let chrome = self
            .chrome
            .borrow_mut()
            .entry(node)
            .or_insert_with(|| {
                Rc::new(PaneChrome {
                    width: Cell::new(px(0.)),
                    strip: RefCell::new(None),
                })
            })
            .clone();
        div()
            .id(("editor-pane", node.as_u64()))
            .bg(cx.theme().background)
            .on_prepaint(move |bounds, window, _| {
                if chrome.width.replace(bounds.size.width) != bounds.size.width {
                    window.refresh();
                }
            })
    }
    fn content_frame(&self, _: &TabGroupContext, _: &mut Window, _: &mut App) -> Stateful<Div> {
        div().id("document-content").min_w_0()
    }
    fn render_tab_bar(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let chrome = self.chrome.borrow().get(&group.node()).cloned();
        let Some(chrome) = chrome else {
            return Empty.into_any_element();
        };
        self.root
            .update(cx, |root, cx| {
                let next = TabStrip::for_pane(
                    root,
                    group.clone(),
                    chrome.width.get(),
                    root.pane_scrolls
                        .get(&group.node())
                        .cloned()
                        .unwrap_or_default(),
                    cx,
                );
                let mut snapshot = chrome.strip.borrow_mut();
                if snapshot.as_ref() != Some(&next) {
                    *snapshot = Some(next);
                }
                let strip = snapshot.as_ref().expect("pane snapshot installed");
                div()
                    .h(strip.height(window, cx))
                    .flex_shrink_0()
                    .min_w_0()
                    .child(strip.render(window, cx))
                    .into_any_element()
            })
            .unwrap_or_else(|_| Empty.into_any_element())
    }
    fn render_active_panel(
        &self,
        panel: AnyView,
        _: &TabGroupContext,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .child(panel)
            .into_any_element()
    }
    fn render_drop_indicator(
        &self,
        indicator: DropIndicator,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.skin
            .tab_group_renderer()
            .render_drop_indicator(indicator, window, cx)
    }
}
