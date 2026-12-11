// Geen extra consolevenster op Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Mutex;

use serde::Serialize;
use tauri::{Manager, State, WebviewWindow};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use werklijst_core::{Item, Label, WeekSummary, Proposal, Store, SOURCE_USER};

struct Db(Mutex<Store>);

type Res<T> = Result<T, String>;

fn run<T>(db: &State<Db>, f: impl FnOnce(&Store) -> anyhow::Result<T>) -> Res<T> {
    let store = db.0.lock().map_err(|_| "database is bezet".to_string())?;
    f(&store).map_err(|e| format!("{e:#}"))
}

#[derive(Serialize)]
struct Snapshot {
    today: String,
    labels: Vec<Label>,
    open_count: i64,
    /// Items waar deze week iets mee is afgerond (voor het Week-filter).
    done_this_week: usize,
    items: Vec<Item>,
    inbox: Vec<Proposal>,
}

/// Alles wat het scherm nodig heeft in één keer.
#[tauri::command]
fn snapshot(db: State<Db>) -> Res<Snapshot> {
    run(&db, |s| {
        Ok(Snapshot {
            today: s.today().format("%Y-%m-%d").to_string(),
            labels: s.labels()?,
            open_count: s.open_count()?,
            done_this_week: s
                .week_summary(s.today())?
                .entries
                .iter()
                .filter(|e| e.finished_on.is_some() || !e.recurring_done.is_empty() || !e.steps_done.is_empty())
                .count(),
            items: s.list_items(None, true)?,
            inbox: s.proposals()?,
        })
    })
}

#[tauri::command]
fn add_label(db: State<Db>, name: String) -> Res<()> {
    run(&db, |s| s.ensure_label(&name).map(|_| ()))
}

#[tauri::command]
fn rename_label(db: State<Db>, old: String, new: String) -> Res<()> {
    run(&db, |s| s.rename_label(&old, &new))
}

#[tauri::command]
fn delete_label(db: State<Db>, name: String) -> Res<()> {
    run(&db, |s| s.delete_label(&name))
}

#[tauri::command]
fn set_label(db: State<Db>, item_id: i64, label: String, on: bool) -> Res<()> {
    run(&db, |s| s.set_label(item_id, &label, on))
}

#[tauri::command]
fn add_item(db: State<Db>, title: String, labels: Vec<String>) -> Res<Item> {
    run(&db, |s| s.add_item(&title, &labels))
}

#[tauri::command]
fn edit_item(db: State<Db>, id: i64, title: String) -> Res<Item> {
    run(&db, |s| s.edit_item(id, &title))
}

/// Weekoverzicht; `offset` 0 = deze week, -1 = vorige week.
#[tauri::command]
fn week_summary(db: State<Db>, offset: i64) -> Res<WeekSummary> {
    run(&db, |s| s.week_summary(s.today() + chrono::Duration::weeks(offset.min(0))))
}

#[tauri::command]
fn set_repeat(db: State<Db>, id: i64, repeat: Option<String>) -> Res<Item> {
    run(&db, |s| s.set_repeat(id, repeat.as_deref()))
}

#[tauri::command]
fn set_item_done(db: State<Db>, id: i64, done: bool) -> Res<()> {
    run(&db, |s| s.set_item_done(id, done).map(|_| ()))
}

#[tauri::command]
fn delete_item(db: State<Db>, id: i64) -> Res<()> {
    run(&db, |s| s.delete_item(id))
}

#[tauri::command]
fn add_step(db: State<Db>, item_id: i64, text: String) -> Res<()> {
    run(&db, |s| s.add_step(item_id, &text, SOURCE_USER).map(|_| ()))
}

#[tauri::command]
fn set_step_done(db: State<Db>, id: i64, done: bool) -> Res<()> {
    run(&db, |s| s.set_step_done(id, done))
}

#[tauri::command]
fn edit_step(db: State<Db>, id: i64, text: String) -> Res<()> {
    run(&db, |s| s.edit_step(id, &text))
}

#[tauri::command]
fn delete_step(db: State<Db>, id: i64) -> Res<()> {
    run(&db, |s| s.delete_step(id))
}

#[tauri::command]
fn add_note(db: State<Db>, item_id: i64, text: String) -> Res<()> {
    run(&db, |s| s.add_note(item_id, &text, SOURCE_USER).map(|_| ()))
}

#[tauri::command]
fn delete_note(db: State<Db>, id: i64) -> Res<()> {
    run(&db, |s| s.delete_note(id))
}

#[tauri::command]
fn approve(db: State<Db>, id: i64, text: Option<String>) -> Res<()> {
    run(&db, |s| s.approve(id, text.as_deref()))
}

#[tauri::command]
fn reject(db: State<Db>, id: i64) -> Res<()> {
    run(&db, |s| s.reject(id))
}

#[tauri::command]
fn approve_all(db: State<Db>) -> Res<usize> {
    run(&db, |s| s.approve_all())
}

/// Snel toevoegen: meerdere regels als stappen onder een bestaand item, of een nieuw item met stappen.
#[tauri::command]
fn quick_add(
    db: State<Db>,
    item_id: Option<i64>,
    new_title: Option<String>,
    labels: Option<Vec<String>>,
    lines: Vec<String>,
) -> Res<i64> {
    run(&db, |s| {
        let id = match (item_id, new_title) {
            (Some(id), _) => id,
            (None, Some(t)) => s.add_item(&t, labels.as_deref().unwrap_or(&[]))?.id,
            (None, None) => anyhow::bail!("kies een item of typ een nieuwe titel"),
        };
        for line in lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
            s.add_step(id, line, SOURCE_USER)?;
        }
        Ok(id)
    })
}

#[tauri::command]
fn hide_quick(app: tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("quick") {
        let _ = w.hide();
    }
}

fn toggle_quick(win: &WebviewWindow) {
    if win.is_visible().unwrap_or(false) {
        let _ = win.hide();
    } else {
        let _ = win.center();
        let _ = win.show();
        let _ = win.set_focus();
        let _ = win.eval("window.openQuick && window.openQuick()");
    }
}

fn main() {
    // `Werklijst --mcp` start de MCP-server in plaats van het venster.
    if std::env::args().any(|a| a == "--mcp" || a == "mcp") {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let res = rt.block_on(async { werklijst_mcp::serve_stdio(Store::open_default()?).await });
        if let Err(e) = res {
            eprintln!("werklijst mcp: {e:#}");
            std::process::exit(1);
        }
        return;
    }

    let store = Store::open_default().expect("database openen");
    let quick_key = Shortcut::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::Space);

    tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    if event.state() == ShortcutState::Pressed && shortcut == &quick_key {
                        if let Some(w) = app.get_webview_window("quick") {
                            toggle_quick(&w);
                        }
                    }
                })
                .build(),
        )
        .manage(Db(Mutex::new(store)))
        .setup(move |app| {
            if let Err(e) = app.global_shortcut().register(quick_key) {
                eprintln!("sneltoets niet geregistreerd: {e}");
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Het snel-venster verdwijnt zodra je ergens anders klikt.
            if window.label() == "quick" {
                if let tauri::WindowEvent::Focused(false) = event {
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            add_label,
            rename_label,
            delete_label,
            set_label,
            add_item,
            edit_item,
            set_item_done,
            set_repeat,
            week_summary,
            delete_item,
            add_step,
            set_step_done,
            edit_step,
            delete_step,
            add_note,
            delete_note,
            approve,
            reject,
            approve_all,
            quick_add,
            hide_quick
        ])
        .run(tauri::generate_context!())
        .expect("Werklijst starten");
}
