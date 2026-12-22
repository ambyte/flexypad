#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
#[cfg(feature = "ai")]
mod ai;
mod app;
mod brackets;
mod comment;
mod compare;
mod document;
mod encoding;
mod files;
mod format;
mod hashes;
mod http;
mod i18n;
mod indent;
mod instance;
mod language;
mod links;
mod markdown;
mod marks;
mod search;
mod session;
mod settings;
mod system_tools;
mod tab_groups;
mod text_tools;
mod themes;
mod updates;

use gpui_kit::component::TitleBar;
use gpui_kit::*;

use crate::app::FlexyPad;
use crate::settings::Settings;
// Icons used by the toolbar that the default bundle does not include.
gpui_kit::assets::icon_assets!(
    ToolbarIcons,
    [
        FilePlus,
        Save,
        SaveAll,
        TextWrap,
        WandSparkles,
        MessageSquareCode,
        Pin,
        GitCompare,
        FileDiff,
        SquarePen,
        CaseSensitive,
        WholeWord,
        Regex,
        Replace
    ]
);

pub(crate) const APP_ICON_PATH: &str = "assets/flexypad.svg";

/// The default gpui-kit assets plus the toolbar icons and embedded application icon.
struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if path == APP_ICON_PATH {
            return Ok(Some(std::borrow::Cow::Borrowed(include_bytes!(
                "../assets/flexypad.svg"
            ))));
        }
        if let Some(bytes) = ToolbarIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ToolbarIcons.list(path)?);
        if APP_ICON_PATH.starts_with(path) {
            paths.push(APP_ICON_PATH.into());
        }
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

fn main() {
    updates::initialize();
    let (paths, instance) = match instance::launch_paths(std::env::args_os().skip(1))
        .and_then(|paths| instance::acquire(&paths).map(|instance| (paths, instance)))
    {
        Ok(launch) => launch,
        Err(error) => {
            eprintln!("FlexyPad: {error}");
            std::process::exit(1);
        }
    };
    let receiver = match instance {
        instance::Instance::Primary(receiver) => receiver,
        // The running instance has been activated with our paths.
        instance::Instance::Forwarded => return,
    };
    let settings = Settings::load();
    i18n::apply(settings.ui_language);

    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_http_client(std::sync::Arc::new(http::UreqClient::new()));
            actions::bind_keys(cx);
            themes::watch(settings.color_theme.clone(), cx);

            // Closing the last window ends the process.
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let opening = gpui_kit::open_window(
                WindowOptions {
                    // Match the desktop entry on Wayland and WM_CLASS on X11.
                    #[cfg(target_os = "linux")]
                    app_id: Some("flexypad".into()),
                    ..TitleBar::window_options()
                },
                cx,
                move |window, cx| cx.new(|cx| FlexyPad::new(settings, paths, window, cx)),
            );

            // Later launches send their paths here; open them and bring the window forward.
            cx.spawn(async move |cx| {
                let (handle, view) = opening.await.expect("failed to open window");
                cx.update(|cx| cx.activate(true));
                loop {
                    while let Ok(paths) = receiver.try_recv() {
                        let view = view.clone();
                        let result = handle.update(cx, move |_, window, cx| {
                            view.update(cx, |this, cx| this.open_paths(paths, window, cx));
                            window.activate_window();
                            cx.activate(true);
                        });
                        if result.is_err() {
                            return;
                        }
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(200))
                        .await;
                }
            })
            .detach();
        });
}
