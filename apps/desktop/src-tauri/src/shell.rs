use crate::commands::State;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, Window, WindowEvent, window::Color};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use xnz_core::{Error, Result};
use xnz_engine::i18n::Lang;

pub const MAIN: &str = "main";
pub const LAUNCHER: &str = "launcher";
const TRAY: &str = "tray";

pub fn lang(app: &AppHandle) -> Lang {
    let set = app.state::<State>().app.store.settings().lang;
    if set == "auto" { Lang::from_tag(&system_lang()) } else { Lang::from_tag(&set) }
}

pub fn system_lang() -> String {
    sys_locale::get_locale().unwrap_or_else(|| "en".into())
}

/// WebView2 fetches Microsoft's own settings when it starts. The interface needs nothing from outside
/// (network tools run in Rust), so its browser cannot find any other computer. The first list repeats
/// what Tauri turns off by default, which setting arguments replaces.
const OFFLINE: &str = concat!(
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection ",
    "--disable-background-networking --disable-component-update --disable-domain-reliability --no-pings ",
    "--no-proxy-server --host-resolver-rules=\"MAP * ~NOTFOUND , EXCLUDE localhost , EXCLUDE *.localhost\""
);

fn window<'a>(app: &'a AppHandle, label: &str) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::default()).additional_browser_args(OFFLINE);
    let env = &app.state::<State>().app.engine.env;
    // Installed, the browser engine keeps its cache in the usual local folder.
    if env.contained { builder.data_directory(env.data_dir.join("webview")) } else { builder }
}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let settings = app.state::<State>().app.store.settings();
    let dark = match settings.theme.as_str() {
        "dark" => true,
        "light" => false,
        _ => dark_system(app),
    };
    // Shown by the `ready` command, once the first frame is drawn.
    window(app, MAIN)
        .title("xnzTools")
        .inner_size(1180.0, 760.0)
        .min_inner_size(720.0, 500.0)
        .center()
        .decorations(false)
        .shadow(true)
        .visible(false)
        .background_color(if dark { Color(20, 19, 18, 255) } else { Color(237, 236, 235, 255) })
        .build()?;
    let _ = set_shortcut(app, "", &settings.shortcut);
    set_tray(app, settings.tray)
}

fn dark_system(_app: &AppHandle) -> bool {
    dark_light::detect().is_ok_and(|m| m == dark_light::Mode::Dark)
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Built on first use: most sessions never open it, and a webview costs memory.
pub fn toggle_launcher(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LAUNCHER) {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
        } else {
            let _ = w.center();
            let _ = w.show();
            let _ = w.set_focus();
        }
        return;
    }
    let app = app.clone();
    // Creating a window inside an event handler deadlocks on Windows.
    std::thread::spawn(move || {
        let _ = window(&app, LAUNCHER)
            .title("xnzTools")
            .inner_size(640.0, 420.0)
            .center()
            .decorations(false)
            .shadow(true)
            .resizable(false)
            .maximizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .visible(false)
            .build();
    });
}

/// Swaps the global shortcut. When the new one can't be taken, the old one stays.
pub fn set_shortcut(app: &AppHandle, old: &str, new: &str) -> Result<()> {
    if old == new {
        return Ok(());
    }
    let keys = app.global_shortcut();
    if !new.is_empty() {
        keys.on_shortcut(new, |app, _, e| {
            if e.state == ShortcutState::Pressed {
                toggle_launcher(app);
            }
        })
        .map_err(|e| Error::param("shortcut", e.to_string()))?;
    }
    if !old.is_empty() {
        let _ = keys.unregister(old);
    }
    Ok(())
}

pub fn set_tray(app: &AppHandle, on: bool) -> tauri::Result<()> {
    if !on {
        app.remove_tray_by_id(TRAY);
        return Ok(());
    }
    if app.tray_by_id(TRAY).is_some() {
        return Ok(());
    }
    let l = lang(app);
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", l.text("ui.tray_open"), true, None::<&str>)?,
            &MenuItem::with_id(app, "search", l.text("ui.search"), true, None::<&str>)?,
            &MenuItem::with_id(app, "quit", l.text("ui.quit"), true, None::<&str>)?,
        ],
    )?;
    let mut tray = TrayIconBuilder::with_id(TRAY)
        .tooltip("xnzTools")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "open" => show_main(app),
            "search" => toggle_launcher(app),
            "quit" => quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else { return };
    let app = window.app_handle();
    api.prevent_close();
    if window.label() == LAUNCHER || app.state::<State>().app.store.settings().tray {
        let _ = window.hide();
    } else {
        quit(app);
    }
}

/// Leaves, asking first when something is still running.
pub fn quit(app: &AppHandle) {
    let running = app.state::<State>().app.engine.active_jobs();
    if running == 0 {
        return app.exit(0);
    }
    let l = lang(app);
    let handle = app.clone();
    let buttons = MessageDialogButtons::OkCancelCustom(l.text("ui.quit_anyway").into(), l.text("ui.keep_working").into());
    app.dialog().message(l.text("ui.quit_running")).title("xnzTools").kind(MessageDialogKind::Warning).buttons(buttons).show(
        move |yes| {
            if yes {
                handle.exit(0);
            }
        },
    );
}
