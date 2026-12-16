use super::{AgentChat, ChatItem, user_message_view};
use crate::ai::config::{AiSettings, ModelEntry};
use crate::app::agent_settings::AiStore;
use gpui_kit::test::{TestSupportExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, ScrollDelta, Styled as _, TestAppContext, Window, WindowBounds, WindowOptions, div,
    point, px, size,
};

const MESSAGE: &str = "Keep **markdown** and <tags> & entities literal.\nSecond line: Привет";

struct MessageHost;

impl Render for MessageHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().p_4().child(
            div()
                .id("sent-message")
                .test_support()
                .child(user_message_view(42, MESSAGE)),
        )
    }
}

#[gpui_kit::test]
fn chat_scrolls_only_when_messages_overflow(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let opening = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(400.), px(900.)),
                ))),
                ..Default::default()
            },
            cx,
            |window, cx| {
                let store = cx.new(|_| {
                    AiStore::from_settings(AiSettings {
                        models: vec![ModelEntry {
                            provider: "test".into(),
                            model: "test".into(),
                        }],
                        ..Default::default()
                    })
                });
                cx.new(|cx| {
                    let mut chat = AgentChat::new(store, window, cx);
                    chat.push(ChatItem::User("Short question".into()));
                    chat.push(ChatItem::Assistant(
                        "Short answer.\n\n```sh\necho hello\n```".into(),
                    ));
                    chat.scroll.scroll_to_bottom();
                    chat
                })
            },
        )
    });
    let (handle, chat) = crate::app::finish_opening_test_window(cx, opening).unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let scroll = chat.read(cx).scroll.clone();
        assert_eq!(
            scroll.max_offset().y,
            px(0.),
            "short chat must not overflow"
        );
        assert_eq!(
            scroll.offset().y,
            px(0.),
            "auto-follow must not hide the top"
        );
        window.scroll(
            "agent-messages",
            ScrollDelta::Pixels(point(px(0.), px(-100.))),
            cx,
        );
        assert_eq!(
            scroll.offset().y,
            px(0.),
            "wheel must not move short content"
        );

        chat.update(cx, |chat, cx| {
            chat.push(ChatItem::Assistant(
                "A line of the longer answer.\n\n".repeat(60),
            ));
            chat.scroll.scroll_to_bottom();
            cx.notify();
        });
        window.render_frame(cx);
        assert!(scroll.max_offset().y > px(0.), "long chat must overflow");
        assert_eq!(scroll.offset().y, -scroll.max_offset().y);
        let rail = window.find("agent-chat-scrollbar");
        let rail_bounds = rail.bounds();
        assert!(rail.visible(), "the rail must remain visible at the bottom");
        let viewport_bounds = window.find("agent-messages").bounds();
        assert_eq!(rail_bounds.top(), viewport_bounds.top());
        assert_eq!(rail_bounds.bottom(), viewport_bounds.bottom());
        window.drag(
            point(rail_bounds.center().x, rail_bounds.bottom() - px(8.)),
            point(rail_bounds.center().x, rail_bounds.top()),
            cx,
        );
        assert_eq!(
            scroll.offset().y,
            px(0.),
            "dragging the bottom thumb must reach the top"
        );
        assert_eq!(window.find("agent-chat-scrollbar").bounds(), rail_bounds);
        window.drag(
            point(rail_bounds.center().x, rail_bounds.top() + px(8.)),
            point(rail_bounds.center().x, rail_bounds.bottom()),
            cx,
        );
        assert_eq!(
            scroll.offset().y,
            -scroll.max_offset().y,
            "dragging the top thumb must reach the bottom"
        );
        assert_eq!(window.find("agent-chat-scrollbar").bounds(), rail_bounds);
        let bottom = scroll.offset().y;
        window.scroll(
            "agent-messages",
            ScrollDelta::Pixels(point(px(0.), px(100.))),
            cx,
        );
        assert!(
            scroll.offset().y > bottom,
            "long chat must respond to the wheel"
        );

        chat.update(cx, |chat, cx| {
            chat.items.truncate(2);
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(scroll.max_offset().y, px(0.));
        assert_eq!(
            scroll.offset().y,
            px(0.),
            "shrinking content must restore the top"
        );
    })
    .unwrap();
    cx.simulate_window_resize(handle, size(px(400.), px(180.)));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let scroll = &chat.read(cx).scroll;
        assert!(scroll.max_offset().y > px(0.));
        scroll.scroll_to_bottom();
    })
    .unwrap();
    cx.simulate_window_resize(handle, size(px(400.), px(900.)));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let scroll = &chat.read(cx).scroll;
        assert_eq!(scroll.max_offset().y, px(0.));
        assert_eq!(
            scroll.offset().y,
            px(0.),
            "enlarging the panel must restore the top"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn sent_user_message_can_be_selected_and_copied(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let opening = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| MessageHost)
        })
    });
    let (handle, _) = crate::app::finish_opening_test_window(cx, opening).unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click_at("sent-message", point(px(8.), px(8.)), cx);
        window.press("secondary-a", cx);
        window.press("secondary-c", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some(MESSAGE)
        );
    })
    .unwrap();
}
