//! The desktop app: the same screens as in the browser, with the engine
//! running natively and real windows for opening and saving.
//!
//! The screens get no access to files. They hand over text, and this program
//! writes it only to a file that the person chose in a window of the system.

// No extra console window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod menu;

use archsim_engine::api;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

/// Larger than any design; the screens refuse more as well.
const MOST_BYTES: u64 = 5_000_000;

/// The simulations now running, by the number the screens gave them.
#[derive(Default)]
struct Running(Mutex<HashMap<u32, Arc<AtomicBool>>>);

/// Answers with the engine's JSON, or with nothing when it was stopped.
#[tauri::command]
async fn simulate(id: u32, request: String, running: State<'_, Running>) -> Result<Response, String> {
    let stop = running.0.lock().unwrap().entry(id).or_default().clone();
    let answer = tauri::async_runtime::spawn_blocking(move || api::answer(request.as_bytes(), &stop)).await;
    running.0.lock().unwrap().remove(&id);
    let answer = answer.map_err(|_| "The simulation stopped unexpectedly.".to_string())?;
    Ok(Response::new(answer.unwrap_or_default()))
}

#[tauri::command]
fn stop(ids: Vec<u32>, running: State<'_, Running>) {
    // Told before the simulation has begun, it will find this and not start.
    let mut running = running.0.lock().unwrap();
    for id in ids {
        running.entry(id).or_default().store(true, Relaxed);
    }
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Format {
    Design,
    Report,
}
impl Format {
    fn filter(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Format::Design => ("Design", &["json"]),
            Format::Report => ("Web page", &["html"]),
        }
    }
}

/// The designs that the person opened or saved, and when this program last saw
/// each file change. The screens know them only by their place in this list.
#[derive(Default)]
struct Files(Mutex<Vec<(PathBuf, Option<SystemTime>)>>);
impl Files {
    fn keep(&self, path: PathBuf) -> usize {
        let changed = changed(&path);
        let mut files = self.0.lock().unwrap();
        files.push((path, changed));
        files.len() - 1
    }
    /// The file, unless something else changed or removed it since.
    fn same(&self, id: usize) -> Option<PathBuf> {
        let (path, seen) = self.0.lock().unwrap().get(id)?.clone();
        (seen.is_some() && changed(&path) == seen).then_some(path)
    }
}
fn changed(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}
fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

#[derive(Serialize)]
struct Opened {
    id: usize,
    name: String,
    text: String,
}

/// The file that was chosen. None when the window was closed.
#[tauri::command]
async fn open_design(app: AppHandle, files: State<'_, Files>) -> Result<Option<Opened>, String> {
    let (name, ends) = Format::Design.filter();
    let Some(file) = app.dialog().file().add_filter(name, ends).blocking_pick_file() else { return Ok(None) };
    let path = file.into_path().map_err(|e| e.to_string())?;
    let text = read(path.clone())?;
    Ok(Some(Opened { name: name_of(&path), id: files.keep(path), text }))
}
fn read(path: PathBuf) -> Result<String, String> {
    let size = std::fs::metadata(&path).map_err(|e| format!("The file could not be opened: {e}"))?.len();
    if size > MOST_BYTES {
        return Err("This file is too large to be a design.".into());
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("The file could not be opened: {e}"))?;
    String::from_utf8(bytes).map_err(|_| "This file is not an Arch Simulator design.".into())
}

#[derive(Serialize)]
struct Saved {
    id: usize,
    name: String,
}

/// Saves to a file the person chose before, or asks where. None when that
/// window was closed.
#[tauri::command]
async fn save(
    app: AppHandle,
    name: String,
    text: String,
    format: Format,
    id: Option<usize>,
    files: State<'_, Files>,
) -> Result<Option<Saved>, String> {
    let path = match id.and_then(|id| files.same(id)) {
        Some(path) => path,
        None => {
            let (label, ends) = format.filter();
            let window = app.dialog().file().add_filter(label, ends).set_file_name(&name);
            let Some(file) = window.blocking_save_file() else { return Ok(None) };
            let mut path = file.into_path().map_err(|e| e.to_string())?;
            if path.extension().is_none() {
                path.set_extension(ends[0]);
            }
            path
        }
    };
    write(&path, &text)?;
    Ok(Some(Saved { name: name_of(&path), id: files.keep(path) }))
}
/// Writes beside the old file first, so a full disk never costs the old one.
fn write(path: &Path, text: &str) -> Result<(), String> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    let part = path.with_file_name(name);
    std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, path)).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("The file could not be saved: {e}")
    })
}

/// Shows a report in the person's own browser, where it can be printed.
#[tauri::command]
async fn show_report(app: AppHandle, html: String) -> Result<(), String> {
    let folder = app.path().app_cache_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&folder).map_err(|e| format!("The report could not be written: {e}"))?;
    let path = folder.join("report.html");
    write(&path, &html)?;
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| format!("No browser could be started: {e}. Save the report as a page instead."))
}

#[tauri::command]
fn copy(app: AppHandle, text: String) -> Result<(), String> {
    app.clipboard().write_text(text).map_err(|e| format!("Copying did not work: {e}"))
}

/// On Linux the desktop decides which buttons a title bar has. Where no desktop
/// runs, as under Windows, GTK shows no more than a tiny button to close.
#[cfg(target_os = "linux")]
fn title_bar() {
    use gtk::prelude::*;
    if std::env::var_os("XDG_CURRENT_DESKTOP").is_some_and(|d| !d.is_empty()) {
        return;
    }
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_decoration_layout(Some("menu:minimize,maximize,close"));
    }
    let style = gtk::CssProvider::new();
    let css = b"headerbar.titlebar, .titlebar { min-height: 38px; padding: 0 4px; }
        .titlebar button.titlebutton { min-width: 40px; min-height: 30px; margin: 2px 0; padding: 0; color: #17191c; }
        .titlebar button.titlebutton:hover { background: #dfe5e7; }
        .titlebar button.titlebutton.close:hover { background: #c92222; color: #fff; }";
    if let (Ok(()), Some(screen)) = (style.load_from_data(css), gtk::gdk::Screen::default()) {
        gtk::StyleContext::add_provider_for_screen(&screen, &style, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
}

fn main() {
    // `arch-simulator mcp` serves a coding agent and opens no window.
    if std::env::args().skip(1).eq(["mcp"]) {
        if let Err(e) = archsim_mcp::run() {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(Running::default())
        .manage(Files::default())
        .menu(menu::bar)
        .on_menu_event(menu::chosen)
        .setup(|_app| {
            #[cfg(target_os = "linux")]
            title_bar();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            simulate,
            stop,
            open_design,
            save,
            show_report,
            copy,
            menu::menu_state,
            menu::menu_examples,
            menu::context_menu
        ])
        .run(tauri::generate_context!())
        .expect("the window could not be opened");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_something_else_changed_is_asked_about_again() {
        let path = std::env::temp_dir().join(format!("archsim-files-{}.json", std::process::id()));
        write(&path, "mine").unwrap();
        let files = Files::default();
        let id = files.keep(path.clone());
        assert_eq!(files.same(id), Some(path.clone()));
        assert_eq!(files.same(id + 1), None);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();
        assert_eq!(files.same(id), None);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(files.same(id), None);
    }

    #[test]
    fn saving_replaces_the_file_and_leaves_nothing_else() {
        let folder = std::env::temp_dir().join(format!("archsim-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a design.json");
        write(&path, "old").unwrap();
        write(&path, "new").unwrap();
        assert_eq!(read(path.clone()).unwrap(), "new");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        assert!(write(&folder.join("missing/x.json"), "x").unwrap_err().contains("could not be saved"));
        std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        assert!(read(path.clone()).unwrap_err().contains("not an Arch Simulator design"));
        std::fs::write(&path, vec![b' '; MOST_BYTES as usize + 1]).unwrap();
        assert!(read(path).unwrap_err().contains("too large"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
