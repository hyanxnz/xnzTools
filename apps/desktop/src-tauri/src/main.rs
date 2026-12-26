#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Desktop shell: windows, shortcuts, tray and a thin layer of commands over `xnz-engine`.

mod commands;
mod events;
mod media;
mod shell;

use commands::State;
use std::path::PathBuf;
use tauri::Manager;
use tauri_plugin_window_state::StateFlags;

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Files named on the command line. Anything that isn't an existing path is ignored.
fn paths_in(args: &[String], cwd: &str) -> Vec<PathBuf> {
    args.iter().skip(1).filter(|a| !a.starts_with("--")).map(|a| PathBuf::from(cwd).join(a)).filter(|p| p.exists()).collect()
}

fn main() {
    let state_flags = StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED;
    // An absolute name wins over the folder the plugin would pick.
    let window_state = xnz_core::Env::detect().data_dir.join("window.json").to_string_lossy().into_owned();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            // `xnzTools.exe --search` lets other launchers and macro keys open the quick search.
            if args.iter().any(|a| a == "--search") {
                return shell::toggle_launcher(app);
            }
            app.state::<State>().inbox.push(app, paths_in(&args, &cwd));
            shell::show_main(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(state_flags)
                .with_filename(window_state)
                .with_denylist(&[shell::LAUNCHER])
                .build(),
        )
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .register_asynchronous_uri_scheme_protocol("xnz", media::serve)
        .setup(|app| {
            let args: Vec<String> = std::env::args().collect();
            let cwd = std::env::current_dir().unwrap_or_default();
            app.manage(State::new(app.handle(), paths_in(&args, &cwd.to_string_lossy())));
            shell::setup(app.handle())?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::ready,
            commands::show_main,
            commands::call,
            commands::cancel_call,
            commands::run_text,
            commands::submit,
            commands::submit_workflow,
            commands::cancel_job,
            commands::undo_job,
            commands::list_files,
            commands::probe,
            commands::suggest,
            commands::preview,
            commands::pick_files,
            commands::pick_folder,
            commands::pick_save,
            commands::save_text,
            commands::read_text,
            commands::copy_text,
            commands::set_settings,
            commands::set_favorites,
            commands::touch_recent,
            commands::save_presets,
            commands::save_workflow,
            commands::delete_workflow,
            commands::import_workflow,
            commands::export_workflow,
            commands::history,
            commands::clear_history,
            commands::export_settings,
            commands::import_settings,
        ])
        .on_window_event(shell::on_window_event)
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                app.state::<State>().previews.clear();
            }
        }),
        Err(e) => {
            eprintln!("xnzTools could not start: {e}");
            std::process::exit(1);
        }
    }
}
