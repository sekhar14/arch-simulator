//! The menu bar and the right-click menus, drawn by the system. Most entries
//! only tell the screens what was chosen, by the names used in web/src/Shell.tsx.

use tauri::menu::{AboutMetadata, CheckMenuItem, ContextMenu, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, Wry};

/// The entries that change while the program runs.
pub struct Bar {
    undo: MenuItem<Wry>,
    redo: MenuItem<Wry>,
    delete: MenuItem<Wry>,
    run: MenuItem<Wry>,
    stop: MenuItem<Wry>,
    report: Submenu<Wry>,
    examples: Submenu<Wry>,
    parts: CheckMenuItem<Wry>,
    settings: CheckMenuItem<Wry>,
    results: CheckMenuItem<Wry>,
}

pub fn bar(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let item = |id: &str, text: &str, keys: Option<&str>| MenuItem::with_id(app, id, text, true, keys);
    let check = |id: &str, text: &str| CheckMenuItem::with_id(app, id, text, true, true, None::<&str>);
    let line = || PredefinedMenuItem::separator(app);
    let about = PredefinedMenuItem::about(
        app,
        Some("About Arch Simulator"),
        Some(AboutMetadata {
            name: Some("Arch Simulator".into()),
            version: Some(env!("CARGO_PKG_VERSION").into()),
            comments: Some("Draw a system, send traffic through it, and see where it breaks.".into()),
            license: Some("MIT".into()),
            icon: app.default_window_icon().cloned(),
            ..Default::default()
        }),
    )?;

    let bar = Bar {
        undo: item("undo", "&Undo", Some("CmdOrCtrl+Z"))?,
        redo: item("redo", "&Redo", Some(if cfg!(target_os = "macos") { "Cmd+Shift+Z" } else { "Ctrl+Y" }))?,
        // Without a shortcut: Delete must keep working inside text.
        delete: item("delete", "&Delete", None)?,
        run: item("run", "&Run the simulation", Some("CmdOrCtrl+Enter"))?,
        stop: item("stop", "&Stop", None)?,
        report: Submenu::with_items(
            app,
            "&Report",
            false,
            &[
                &item("report-open", "&Open in the browser", None)?,
                &item("report-save", "&Save as a page...", None)?,
                &item("report-copy", "&Copy as text", None)?,
            ],
        )?,
        examples: Submenu::new(app, "&Examples", true)?,
        parts: check("parts", "&Parts panel")?,
        settings: check("settings", "&Settings panel")?,
        results: check("results", "&Results panel")?,
    };

    let file = Submenu::with_items(
        app,
        "&File",
        true,
        &[
            &item("new", "&New", Some("CmdOrCtrl+N"))?,
            &item("open", "&Open...", Some("CmdOrCtrl+O"))?,
            &bar.examples,
            &line()?,
            &item("save", "&Save", Some("CmdOrCtrl+S"))?,
            &item("save-as", "Save &as...", Some("CmdOrCtrl+Shift+S"))?,
            &line()?,
            &bar.report,
        ],
    )?;
    let edit = Submenu::with_items(app, "&Edit", true, &[&bar.undo, &bar.redo, &line()?])?;
    // On Linux the page has these keys already, and the menu would need libxdo.
    #[cfg(not(target_os = "linux"))]
    edit.append_items(&[
        &PredefinedMenuItem::cut(app, None)?,
        &PredefinedMenuItem::copy(app, None)?,
        &PredefinedMenuItem::paste(app, None)?,
    ])?;
    edit.append_items(&[
        &bar.delete,
        &item("select-all", "Select &all", Some("CmdOrCtrl+A"))?,
        &line()?,
        &item("find", "&Find a part", Some("CmdOrCtrl+F"))?,
    ])?;
    let run = Submenu::with_items(app, "&Run", true, &[&bar.run, &bar.stop])?;
    let view = Submenu::with_items(
        app,
        "&View",
        true,
        &[
            &item("zoom-in", "Zoom &in", Some("CmdOrCtrl+="))?,
            &item("zoom-out", "Zoom &out", Some("CmdOrCtrl+-"))?,
            &item("fit", "Show &everything", Some("CmdOrCtrl+0"))?,
            &line()?,
            &bar.parts,
            &bar.results,
            &bar.settings,
            &line()?,
            &item("full-screen", "&Full screen", Some(if cfg!(target_os = "macos") { "Ctrl+Cmd+F" } else { "F11" }))?,
        ],
    )?;

    let menu = Menu::new(app)?;
    // A Mac keeps these two under the name of the program.
    #[cfg(target_os = "macos")]
    menu.append(&Submenu::with_items(
        app,
        "Arch Simulator",
        true,
        &[&about, &line()?, &PredefinedMenuItem::quit(app, None)?],
    )?)?;
    #[cfg(not(target_os = "macos"))]
    file.append_items(&[&line()?, &item("quit", "&Quit", Some("Ctrl+Q"))?])?;
    menu.append_items(&[&file, &edit, &run, &view])?;
    #[cfg(not(target_os = "macos"))]
    menu.append(&Submenu::with_items(app, "&Help", true, &[&about])?)?;
    app.manage(bar);
    Ok(menu)
}

pub fn chosen(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        "quit" => app.exit(0),
        "full-screen" => {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_fullscreen(!window.is_fullscreen().unwrap_or(false));
            }
        }
        id => {
            let _ = app.emit("menu", id);
        }
    }
}

#[derive(serde::Deserialize)]
pub struct Now {
    title: String,
    undo: bool,
    redo: bool,
    selected: bool,
    running: bool,
    report: bool,
    parts: bool,
    settings: bool,
    results: bool,
}

/// Greys out what is not possible now, and names the design in the title bar.
#[tauri::command]
pub fn menu_state(state: Now, bar: State<'_, Bar>, window: WebviewWindow) -> tauri::Result<()> {
    window.set_title(&state.title)?;
    bar.undo.set_enabled(state.undo)?;
    bar.redo.set_enabled(state.redo)?;
    bar.delete.set_enabled(state.selected)?;
    bar.stop.set_enabled(state.running)?;
    bar.report.set_enabled(state.report)?;
    bar.parts.set_checked(state.parts)?;
    bar.settings.set_checked(state.settings)?;
    bar.results.set_checked(state.results)
}

/// The screens know the examples; they tell once.
#[tauri::command]
pub fn menu_examples(names: Vec<String>, app: AppHandle, bar: State<'_, Bar>) -> tauri::Result<()> {
    while bar.examples.remove_at(0)?.is_some() {}
    for (i, name) in names.iter().enumerate() {
        bar.examples.append(&MenuItem::with_id(&app, format!("example-{i}"), name, true, None::<&str>)?)?;
    }
    Ok(())
}

#[tauri::command]
pub fn context_menu(part: bool, app: AppHandle, window: WebviewWindow) -> tauri::Result<()> {
    let item = |id: &str, text: &str| MenuItem::with_id(&app, id, text, true, None::<&str>);
    let menu = if part {
        Menu::with_items(&app, &[&item("delete", "Delete")?])?
    } else {
        Menu::with_items(
            &app,
            &[
                &item("run", "Run the simulation")?,
                &PredefinedMenuItem::separator(&app)?,
                &item("select-all", "Select all")?,
                &item("fit", "Show everything")?,
            ],
        )?
    };
    menu.popup(window.as_ref().window())
}
