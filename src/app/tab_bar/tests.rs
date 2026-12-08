//! Tab-strip packing and measured-pane-width regression tests.
use super::{Snapshot as _, TabStrip, pack_rows};
use gpui_kit::{AppContext as _, TestAppContext, px};

#[core::prelude::v1::test]
fn packs_tabs_until_the_row_is_full() {
    let rows = pack_rows(&[100.0, 100.0, 100.0, 100.0], 310.0, 0.0);
    assert_eq!(rows, vec![0..3, 3..4]);
}

#[core::prelude::v1::test]
fn moves_the_last_tab_when_the_new_tab_button_does_not_fit() {
    let rows = pack_rows(&[100.0, 100.0, 100.0], 310.0, 40.0);
    assert_eq!(rows, vec![0..2, 2..3]);
}

#[core::prelude::v1::test]
fn keeps_a_wide_tab_on_its_own_row() {
    let rows = pack_rows(&[50.0, 500.0, 50.0], 300.0, 40.0);
    assert_eq!(rows, vec![0..1, 1..2, 2..3]);
}

#[core::prelude::v1::test]
fn empty_strip_has_one_row() {
    assert_eq!(pack_rows(&[], 300.0, 40.0), vec![0..0]);
}

#[gpui_kit::test]
fn multiline_rows_use_the_measured_pane_width_not_the_window(cx: &mut TestAppContext) {
    let (handle, view) = crate::app::tools::tests::fixture(cx);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |root, cx| {
            for _ in 0..8 {
                root.new_untitled(window, cx);
            }
            root.settings.multiline_tabs = true;
            let mut strip = TabStrip::take(root, cx);
            strip.width = px(260.);
            let narrow = strip.rows(window, cx);
            strip.width = px(1000.);
            let wide = strip.rows(window, cx);
            assert!(narrow.len() > wide.len());
            root.session_task = None;
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| view.update(cx, |root, _| root.session_task = None));
}
