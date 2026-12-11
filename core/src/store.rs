//! Opslag in één SQLite-bestand. De app en de MCP-server gebruiken allebei deze kern.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use chrono::{Local, NaiveDate};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::parse::{parse_step, short_date};
use crate::repeat::{Rule, split_title};

/// Wie iets heeft toegevoegd.
pub const SOURCE_USER: &str = "user";
pub const SOURCE_CLAUDE: &str = "claude";

/// Label op een item, zoals "Klant" of "App". Een item kan er meerdere hebben, of geen.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Label {
    pub id: i64,
    pub name: String,
    pub open_count: i64,
}

/// Naam van het overzicht met alle items. Geen label.
pub const OVERVIEW: &str = "To Do";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Step {
    pub id: i64,
    pub item_id: i64,
    pub text: String,
    /// Geplande datum, `YYYY-MM-DD`.
    pub due: Option<String>,
    pub done: bool,
    /// Datum van afvinken, `YYYY-MM-DD`.
    pub done_on: Option<String>,
    pub created_on: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Note {
    pub id: i64,
    pub item_id: i64,
    pub text: String,
    /// Datum waarop de notitie is geschreven, `YYYY-MM-DD`.
    pub written_on: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Item {
    pub id: i64,
    /// Labels, bijv. ["Klant"]. Leeg = alleen in het overzicht.
    pub labels: Vec<String>,
    pub title: String,
    pub done: bool,
    pub done_on: Option<String>,
    pub created_on: String,
    /// Herhaling, bijv. "elke di" of "elke 2 weken vr". Leeg = eenmalig.
    pub repeat: Option<String>,
    /// Bij een terugkerend item: de volgende keer, `YYYY-MM-DD`.
    pub next_on: Option<String>,
    /// Bij een terugkerend item: wanneer het voor het laatst is afgerond.
    pub last_done: Option<String>,
    pub steps: Vec<Step>,
    /// Nieuwste eerst.
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProposalKind {
    /// Nieuw item, optioneel met labels (bijv. ["Klant"]). Zonder labels staat het alleen in het overzicht.
    Item {
        title: String,
        #[serde(default)]
        labels: Vec<String>,
        /// Oude vorm (één groep); wordt als label gelezen.
        #[serde(default, skip_serializing)]
        #[schemars(skip)]
        group: Option<String>,
        /// Terugkerend item: bijv. "elke di", "elke werkdag", "elke 2 weken vr", "elke maand de 1e".
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repeat: Option<String>,
    },
    /// Nieuwe stap onder een bestaand item. Mag een datum achteraan hebben ("vr", "11 dec") of "gedaan:" vooraan.
    Step { item_id: i64, text: String },
    /// Notitie bij een bestaand item.
    Note { item_id: i64, text: String },
    /// Een item of stap afvinken. Laat `step_id` weg om het hele item af te vinken.
    Done { item_id: i64, step_id: Option<i64> },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Proposal {
    pub id: i64,
    /// Waar het vandaan komt, bijv. "Transcriptie: sprint refinement".
    pub source: String,
    pub created_at: String,
    #[serde(flatten)]
    pub kind: ProposalKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Upcoming {
    pub item_id: i64,
    pub item_title: String,
    pub labels: Vec<String>,
    pub step: Step,
}

/// Eén item in het weekoverzicht: wat er die week mee gebeurd is.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WeekEntry {
    pub item_id: i64,
    pub title: String,
    pub labels: Vec<String>,
    /// Het item is deze week afgevinkt (datum).
    pub finished_on: Option<String>,
    /// Terugkerend item: data waarop het deze week is afgerond.
    pub recurring_done: Vec<String>,
    /// Stappen die deze week zijn afgevinkt (updates), met datum.
    pub steps_done: Vec<WeekStep>,
    /// Notities van deze week.
    pub notes: Vec<WeekStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WeekStep {
    pub text: String,
    /// `YYYY-MM-DD`.
    pub on: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WeekSummary {
    /// Maandag, `YYYY-MM-DD`.
    pub from: String,
    /// Zondag, `YYYY-MM-DD`.
    pub to: String,
    /// ISO-weeknummer.
    pub week: u32,
    pub entries: Vec<WeekEntry>,
    /// Kant-en-klare tekst om te kopiëren.
    pub text: String,
}

pub struct Store {
    conn: Connection,
    today_override: Option<NaiveDate>,
}

/// Standaardlocatie van het databasebestand. `WERKLIJST_DB` gaat voor.
pub fn default_db_path() -> PathBuf {
    if let Ok(p) = std::env::var("WERKLIJST_DB") {
        return PathBuf::from(p);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    let dir = if cfg!(target_os = "macos") {
        PathBuf::from(home).join("Library/Application Support/Werklijst")
    } else {
        PathBuf::from(home).join(".local/share/werklijst")
    };
    dir.join("werklijst.db")
}

fn iso(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

impl Store {
    pub fn open_default() -> Result<Self> {
        Self::open(&default_db_path())
    }

    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("map {} aanmaken", dir.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("database {} openen", path.display()))?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS groups (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL UNIQUE COLLATE NOCASE,
                position INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS items (
                id INTEGER PRIMARY KEY,
                group_id INTEGER NOT NULL REFERENCES groups(id),
                title TEXT NOT NULL,
                done INTEGER NOT NULL DEFAULT 0,
                done_on TEXT,
                created_on TEXT NOT NULL,
                position INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS steps (
                id INTEGER PRIMARY KEY,
                item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
                text TEXT NOT NULL,
                due TEXT,
                done INTEGER NOT NULL DEFAULT 0,
                done_on TEXT,
                created_on TEXT NOT NULL,
                source TEXT NOT NULL DEFAULT 'user'
             );
             CREATE TABLE IF NOT EXISTS notes (
                id INTEGER PRIMARY KEY,
                item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
                text TEXT NOT NULL,
                written_on TEXT NOT NULL,
                source TEXT NOT NULL DEFAULT 'user'
             );
             CREATE TABLE IF NOT EXISTS labels (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL UNIQUE COLLATE NOCASE,
                position INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS item_labels (
                item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
                label_id INTEGER NOT NULL REFERENCES labels(id) ON DELETE CASCADE,
                PRIMARY KEY (item_id, label_id)
             );
             CREATE TABLE IF NOT EXISTS proposals (
                id INTEGER PRIMARY KEY,
                source TEXT NOT NULL,
                created_at TEXT NOT NULL,
                body TEXT NOT NULL
             );",
        )?;
        let store = Self { conn, today_override: None };
        store.migrate()?;
        store.migrate_v3()?;
        Ok(store)
    }

    /// Versie 1: groepen worden labels. Alles komt in het overzicht; items uit een andere groep dan
    /// "To Do" krijgen die groep als label.
    fn migrate(&self) -> Result<()> {
        let version: i64 = self.conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version >= 1 {
            return self.migrate_v2();
        }
        let tx = self.conn.unchecked_transaction()?;
        let groups: Vec<(i64, String, i64)> = {
            let mut st = tx.prepare("SELECT id, name, position FROM groups ORDER BY position, id")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?
        };
        for (gid, name, pos) in &groups {
            if name.eq_ignore_ascii_case(OVERVIEW) {
                continue;
            }
            tx.execute("INSERT OR IGNORE INTO labels (name, position) VALUES (?1, ?2)", params![name, pos])?;
            let lid: i64 = tx.query_row("SELECT id FROM labels WHERE name = ?1", [name], |r| r.get(0))?;
            tx.execute(
                "INSERT OR IGNORE INTO item_labels (item_id, label_id) SELECT id, ?2 FROM items WHERE group_id = ?1",
                params![gid, lid],
            )?;
        }
        tx.execute("INSERT OR IGNORE INTO groups (name, position) VALUES (?1, 0)", [OVERVIEW])?;
        // Eén volgorde voor het overzicht: eerst To Do, dan de andere groepen, elk in hun eigen volgorde.
        tx.execute(
            "UPDATE items SET position = (SELECT rn FROM (
                SELECT i.id, ROW_NUMBER() OVER (ORDER BY (g.name = ?1 COLLATE NOCASE) DESC, g.position, g.id, i.position, i.id) AS rn
                FROM items i JOIN groups g ON g.id = i.group_id) r WHERE r.id = items.id)",
            [OVERVIEW],
        )?;
        tx.execute(
            "UPDATE items SET group_id = (SELECT id FROM groups WHERE name = ?1)",
            [OVERVIEW],
        )?;
        tx.execute_batch("PRAGMA user_version = 1")?;
        tx.commit()?;
        self.migrate_v2()
    }

    /// Versie 2: terugkerende items.
    fn migrate_v2(&self) -> Result<()> {
        let version: i64 = self.conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version >= 2 {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        let has: bool = tx.query_row("SELECT COUNT(*) FROM pragma_table_info('items') WHERE name = 'repeat_rule'", [], |r| r.get::<_, i64>(0))? > 0;
        if !has {
            tx.execute_batch(
                "ALTER TABLE items ADD COLUMN repeat_rule TEXT;
                 ALTER TABLE items ADD COLUMN repeat_anchor TEXT;
                 ALTER TABLE items ADD COLUMN next_on TEXT;
                 ALTER TABLE items ADD COLUMN last_done TEXT;",
            )?;
        }
        tx.execute_batch("PRAGMA user_version = 2")?;
        tx.commit()?;
        Ok(())
    }

    /// Versie 3: logboek van afgeronde keren van terugkerende items (voor het weekoverzicht).
    fn migrate_v3(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS completions (
                id INTEGER PRIMARY KEY,
                item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
                done_on TEXT NOT NULL,
                steps TEXT NOT NULL DEFAULT '[]'
             );
             CREATE INDEX IF NOT EXISTS completions_done_on ON completions(done_on);",
        )?;
        Ok(())
    }

    fn overview_group(&self) -> Result<i64> {
        self.ensure_group(OVERVIEW)
    }

    /// Voor tests: zet de datum van "vandaag" vast.
    pub fn set_today(&mut self, date: NaiveDate) {
        self.today_override = Some(date);
    }

    pub fn today(&self) -> NaiveDate {
        self.today_override.unwrap_or_else(|| Local::now().date_naive())
    }

    // ---------- labels ----------

    pub fn labels(&self) -> Result<Vec<Label>> {
        let mut st = self.conn.prepare(
            "SELECT l.id, l.name, (SELECT COUNT(*) FROM item_labels il JOIN items i ON i.id = il.item_id
                                   WHERE il.label_id = l.id AND i.done = 0)
             FROM labels l ORDER BY l.position, l.id",
        )?;
        let rows = st.query_map([], |r| Ok(Label { id: r.get(0)?, name: r.get(1)?, open_count: r.get(2)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn open_count(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM items WHERE done = 0", [], |r| r.get(0))?)
    }

    fn ensure_group(&self, name: &str) -> Result<i64> {
        self.conn.execute("INSERT OR IGNORE INTO groups (name, position) VALUES (?1, 0)", [name])?;
        Ok(self.conn.query_row("SELECT id FROM groups WHERE name = ?1", [name], |r| r.get(0))?)
    }

    pub fn ensure_label(&self, name: &str) -> Result<i64> {
        let name = name.trim();
        if name.is_empty() {
            bail!("labelnaam is leeg");
        }
        if name.eq_ignore_ascii_case(OVERVIEW) {
            bail!("'{OVERVIEW}' is het overzicht, geen label");
        }
        if let Some(id) = self
            .conn
            .query_row("SELECT id FROM labels WHERE name = ?1", [name], |r| r.get(0))
            .optional()?
        {
            return Ok(id);
        }
        let pos: i64 = self.conn.query_row("SELECT COALESCE(MAX(position), 0) + 1 FROM labels", [], |r| r.get(0))?;
        self.conn.execute("INSERT INTO labels (name, position) VALUES (?1, ?2)", params![name, pos])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn rename_label(&self, old: &str, new: &str) -> Result<()> {
        let n = self.conn.execute("UPDATE labels SET name = ?2 WHERE name = ?1", params![old, new.trim()])?;
        if n == 0 {
            bail!("label '{old}' bestaat niet");
        }
        Ok(())
    }

    /// Verwijdert een label; de items blijven staan.
    pub fn delete_label(&self, name: &str) -> Result<()> {
        self.conn.execute("DELETE FROM labels WHERE name = ?1", [name])?;
        Ok(())
    }

    /// Zet of haalt één label op een item.
    pub fn set_label(&self, item_id: i64, label: &str, on: bool) -> Result<()> {
        self.get_item(item_id)?;
        if on {
            let lid = self.ensure_label(label)?;
            self.conn.execute("INSERT OR IGNORE INTO item_labels (item_id, label_id) VALUES (?1, ?2)", params![item_id, lid])?;
        } else {
            self.conn.execute(
                "DELETE FROM item_labels WHERE item_id = ?1 AND label_id = (SELECT id FROM labels WHERE name = ?2)",
                params![item_id, label],
            )?;
        }
        Ok(())
    }

    fn load_labels(&self, item_id: i64) -> Result<Vec<String>> {
        let mut st = self.conn.prepare(
            "SELECT l.name FROM item_labels il JOIN labels l ON l.id = il.label_id WHERE il.item_id = ?1 ORDER BY l.position, l.id",
        )?;
        let rows = st.query_map([item_id], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---------- items ----------

    fn load_steps(&self, item_id: i64) -> Result<Vec<Step>> {
        let mut st = self.conn.prepare(
            "SELECT id, item_id, text, due, done, done_on, created_on, source FROM steps WHERE item_id = ?1 ORDER BY id",
        )?;
        let rows = st.query_map([item_id], |r| {
            Ok(Step {
                id: r.get(0)?,
                item_id: r.get(1)?,
                text: r.get(2)?,
                due: r.get(3)?,
                done: r.get(4)?,
                done_on: r.get(5)?,
                created_on: r.get(6)?,
                source: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn load_notes(&self, item_id: i64) -> Result<Vec<Note>> {
        let mut st = self.conn.prepare(
            "SELECT id, item_id, text, written_on, source FROM notes WHERE item_id = ?1 ORDER BY written_on DESC, id DESC",
        )?;
        let rows = st.query_map([item_id], |r| {
            Ok(Note { id: r.get(0)?, item_id: r.get(1)?, text: r.get(2)?, written_on: r.get(3)?, source: r.get(4)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn items_where(&self, clause: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<Item>> {
        let sql = format!(
            "SELECT i.id, i.title, i.done, i.done_on, i.created_on, i.repeat_rule, i.next_on, i.last_done
             FROM items i
             WHERE {clause} ORDER BY i.position, i.id"
        );
        let mut st = self.conn.prepare(&sql)?;
        let heads = st
            .query_map(args, |r| {
                Ok(Item {
                    id: r.get(0)?,
                    labels: vec![],
                    title: r.get(1)?,
                    done: r.get(2)?,
                    done_on: r.get(3)?,
                    created_on: r.get(4)?,
                    repeat: r.get(5)?,
                    next_on: r.get(6)?,
                    last_done: r.get(7)?,
                    steps: vec![],
                    notes: vec![],
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        heads
            .into_iter()
            .map(|mut it| {
                it.labels = self.load_labels(it.id)?;
                it.steps = self.load_steps(it.id)?;
                it.notes = self.load_notes(it.id)?;
                Ok(it)
            })
            .collect()
    }

    /// Items, optioneel alleen die met een label. Afgevinkte items alleen met `include_done`.
    /// Label "To Do" of leeg = het hele overzicht.
    pub fn list_items(&self, label: Option<&str>, include_done: bool) -> Result<Vec<Item>> {
        let done = if include_done { "1 = 1" } else { "i.done = 0" };
        match label.filter(|l| !l.trim().is_empty() && !l.eq_ignore_ascii_case(OVERVIEW)) {
            Some(l) => self.items_where(
                &format!(
                    "{done} AND EXISTS (SELECT 1 FROM item_labels il JOIN labels lb ON lb.id = il.label_id
                                         WHERE il.item_id = i.id AND lb.name = ?1 COLLATE NOCASE)"
                ),
                &[&l],
            ),
            None => self.items_where(done, &[]),
        }
    }

    pub fn get_item(&self, id: i64) -> Result<Item> {
        self.items_where("i.id = ?1", &[&id])?
            .pop()
            .ok_or_else(|| anyhow!("item #{id} bestaat niet"))
    }

    pub fn search(&self, query: &str) -> Result<Vec<Item>> {
        let like = format!("%{}%", query.trim());
        self.items_where(
            "(i.title LIKE ?1
              OR EXISTS (SELECT 1 FROM steps s WHERE s.item_id = i.id AND s.text LIKE ?1)
              OR EXISTS (SELECT 1 FROM notes n WHERE n.item_id = i.id AND n.text LIKE ?1))",
            &[&like],
        )
    }

    /// Nieuw item, met nul of meer labels.
    /// Een herhaling achteraan de titel ("... elke di") wordt herkend en ingesteld.
    pub fn add_item(&self, title: &str, labels: &[String]) -> Result<Item> {
        self.add_item_repeating(title, labels, None)
    }

    /// Nieuw item met een expliciete herhaling (of `None`: dan wordt de titel nog bekeken).
    pub fn add_item_repeating(&self, title: &str, labels: &[String], repeat: Option<&str>) -> Result<Item> {
        let today = self.today();
        let (title, rule) = match repeat.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => (title.trim().to_string(), Some(parse_rule(r, today)?)),
            None => match split_title(title, today) {
                Some((t, r)) => (t, Some(r)),
                None => (title.trim().to_string(), None),
            },
        };
        let title = title.as_str();
        if title.is_empty() {
            bail!("titel is leeg");
        }
        let gid = self.overview_group()?;
        let pos: i64 = self.conn.query_row("SELECT COALESCE(MAX(position), 0) + 1 FROM items", [], |r| r.get(0))?;
        self.conn.execute(
            "INSERT INTO items (group_id, title, created_on, position) VALUES (?1, ?2, ?3, ?4)",
            params![gid, title, iso(self.today()), pos],
        )?;
        let id = self.conn.last_insert_rowid();
        for l in labels.iter().filter(|l| !l.trim().is_empty() && !l.eq_ignore_ascii_case(OVERVIEW)) {
            self.set_label(id, l, true)?;
        }
        if let Some(rule) = rule {
            self.apply_rule(id, &rule)?;
        }
        self.get_item(id)
    }

    fn apply_rule(&self, id: i64, rule: &Rule) -> Result<()> {
        let next = rule.first_on_or_after(self.today(), None);
        self.conn.execute(
            "UPDATE items SET repeat_rule = ?2, repeat_anchor = ?3, next_on = ?3, done = 0, done_on = NULL WHERE id = ?1",
            params![id, rule.label(), iso(next)],
        )?;
        Ok(())
    }

    /// Zet of wist de herhaling van een item. Leeg = weer eenmalig.
    pub fn set_repeat(&self, id: i64, text: Option<&str>) -> Result<Item> {
        self.get_item(id)?;
        match text.map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => {
                let rule = parse_rule(t, self.today())?;
                self.apply_rule(id, &rule)?;
            }
            None => {
                self.conn.execute(
                    "UPDATE items SET repeat_rule = NULL, repeat_anchor = NULL, next_on = NULL WHERE id = ?1",
                    [id],
                )?;
            }
        }
        self.get_item(id)
    }

    /// Terugkerende items die vóór of op `today + days` weer aan de beurt zijn.
    pub fn recurring_due(&self, days: i64) -> Result<Vec<Item>> {
        let until = iso(self.today() + chrono::Duration::days(days));
        let mut items = self.items_where("i.done = 0 AND i.next_on IS NOT NULL AND i.next_on <= ?1", &[&until])?;
        items.sort_by(|a, b| a.next_on.cmp(&b.next_on));
        Ok(items)
    }

    pub fn edit_item(&self, id: i64, title: &str) -> Result<Item> {
        self.get_item(id)?;
        if title.trim().is_empty() {
            bail!("titel is leeg");
        }
        self.conn.execute("UPDATE items SET title = ?2 WHERE id = ?1", params![id, title.trim()])?;
        self.get_item(id)
    }

    /// Bij een terugkerend item betekent afvinken: deze keer is afgerond. De stappen gaan weer open
    /// en de volgende datum schuift door. Het item zelf blijft open.
    pub fn set_item_done(&self, id: i64, done: bool) -> Result<Item> {
        if done {
            let row: Option<(Option<String>, Option<String>, Option<String>)> = self
                .conn
                .query_row("SELECT repeat_rule, repeat_anchor, next_on FROM items WHERE id = ?1", [id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .optional()?;
            if let Some((Some(rule_text), anchor, next_on)) = row {
                let today = self.today();
                if let Some(rule) = Rule::parse(&rule_text, today) {
                    let anchor = anchor.as_deref().and_then(parse_iso);
                    let base = next_on.as_deref().and_then(parse_iso).map_or(today, |n| n.max(today));
                    let next = rule.first_after(base, anchor);
                    let done_steps: Vec<WeekStep> = self
                        .load_steps(id)?
                        .into_iter()
                        .filter(|st| st.done)
                        .map(|st| WeekStep { on: st.done_on.unwrap_or_else(|| iso(today)), text: st.text })
                        .collect();
                    self.conn.execute(
                        "INSERT INTO completions (item_id, done_on, steps) VALUES (?1, ?2, ?3)",
                        params![id, iso(today), serde_json::to_string(&done_steps)?],
                    )?;
                    self.conn.execute(
                        "UPDATE items SET next_on = ?2, last_done = ?3, done = 0, done_on = NULL WHERE id = ?1",
                        params![id, iso(next), iso(today)],
                    )?;
                    self.conn.execute("UPDATE steps SET done = 0, done_on = NULL WHERE item_id = ?1", [id])?;
                    return self.get_item(id);
                }
            }
        }
        let on = done.then(|| iso(self.today()));
        let n = self.conn.execute("UPDATE items SET done = ?2, done_on = ?3 WHERE id = ?1", params![id, done, on])?;
        if n == 0 {
            bail!("item #{id} bestaat niet");
        }
        self.get_item(id)
    }

    pub fn delete_item(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM items WHERE id = ?1", [id])?;
        Ok(())
    }

    // ---------- stappen ----------

    /// Voegt een stap toe uit snelle invoer ("gedaan: ...", "... vr").
    pub fn add_step(&self, item_id: i64, raw: &str, source: &str) -> Result<Step> {
        self.get_item(item_id)?;
        let today = self.today();
        let p = parse_step(raw, today);
        if p.text.is_empty() {
            bail!("stap is leeg");
        }
        self.conn.execute(
            "INSERT INTO steps (item_id, text, due, done, done_on, created_on, source) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![item_id, p.text, p.due.map(iso), p.done, p.done.then(|| iso(today)), iso(today), source],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(self.load_steps(item_id)?.into_iter().find(|s| s.id == id).expect("net ingevoegd"))
    }

    pub fn set_step_done(&self, step_id: i64, done: bool) -> Result<()> {
        let on = done.then(|| iso(self.today()));
        let n = self.conn.execute("UPDATE steps SET done = ?2, done_on = ?3 WHERE id = ?1", params![step_id, done, on])?;
        if n == 0 {
            bail!("stap {step_id} bestaat niet");
        }
        Ok(())
    }

    pub fn edit_step(&self, step_id: i64, text: &str) -> Result<()> {
        self.conn.execute("UPDATE steps SET text = ?2 WHERE id = ?1", params![step_id, text.trim()])?;
        Ok(())
    }

    pub fn delete_step(&self, step_id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM steps WHERE id = ?1", [step_id])?;
        Ok(())
    }

    /// Open stappen met een datum tot en met `days` dagen vooruit (achterstallige ook).
    pub fn upcoming(&self, days: i64) -> Result<Vec<Upcoming>> {
        let until = iso(self.today() + chrono::Duration::days(days));
        let mut st = self.conn.prepare(
            "SELECT s.id FROM steps s JOIN items i ON i.id = s.item_id
             WHERE s.done = 0 AND i.done = 0 AND s.due IS NOT NULL AND s.due <= ?1 ORDER BY s.due, s.id",
        )?;
        let ids = st.query_map([until], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out = vec![];
        for sid in ids {
            let item_id: i64 = self.conn.query_row("SELECT item_id FROM steps WHERE id = ?1", [sid], |r| r.get(0))?;
            let item = self.get_item(item_id)?;
            let step = item.steps.iter().find(|s| s.id == sid).cloned().expect("stap bestaat");
            out.push(Upcoming { item_id, item_title: item.title, labels: item.labels, step });
        }
        Ok(out)
    }

    // ---------- weekoverzicht ----------

    /// Wat er in de week van `day` (maandag t/m zondag) is afgerond en bijgewerkt.
    pub fn week_summary(&self, day: NaiveDate) -> Result<WeekSummary> {
        use chrono::Datelike;
        let from = day - chrono::Duration::days(day.weekday().num_days_from_monday() as i64);
        let to = from + chrono::Duration::days(6);
        let (f, t) = (iso(from), iso(to));
        let in_week = |d: &str| d >= f.as_str() && d <= t.as_str();

        let mut ids: Vec<i64> = vec![];
        for sql in [
            "SELECT id FROM items WHERE done = 1 AND done_on BETWEEN ?1 AND ?2",
            "SELECT DISTINCT item_id FROM steps WHERE done = 1 AND done_on BETWEEN ?1 AND ?2",
            "SELECT DISTINCT item_id FROM notes WHERE written_on BETWEEN ?1 AND ?2",
            "SELECT DISTINCT item_id FROM completions WHERE done_on BETWEEN ?1 AND ?2",
        ] {
            let mut st = self.conn.prepare(sql)?;
            for id in st.query_map(params![f, t], |r| r.get::<_, i64>(0))? {
                let id = id?;
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }

        let mut entries = vec![];
        for id in ids {
            let it = self.get_item(id)?;
            let mut recurring_done = vec![];
            let mut steps_done: Vec<WeekStep> = vec![];
            let mut st = self.conn.prepare("SELECT done_on, steps FROM completions WHERE item_id = ?1 AND done_on BETWEEN ?2 AND ?3 ORDER BY done_on")?;
            for row in st.query_map(params![id, f, t], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
                let (on, steps) = row?;
                recurring_done.push(on);
                let logged: Vec<WeekStep> = serde_json::from_str(&steps).unwrap_or_default();
                steps_done.extend(logged.into_iter().filter(|s| in_week(&s.on)));
            }
            steps_done.extend(
                it.steps
                    .iter()
                    .filter(|s| s.done && s.done_on.as_deref().is_some_and(in_week))
                    .map(|s| WeekStep { text: s.text.clone(), on: s.done_on.clone().unwrap() }),
            );
            steps_done.sort_by(|a, b| a.on.cmp(&b.on));
            let notes = it
                .notes
                .iter()
                .filter(|n| in_week(&n.written_on))
                .rev()
                .map(|n| WeekStep { text: n.text.clone(), on: n.written_on.clone() })
                .collect();
            let finished_on = it.done_on.clone().filter(|d| it.done && in_week(d));
            entries.push(WeekEntry { item_id: id, title: it.title, labels: it.labels, finished_on, recurring_done, steps_done, notes });
        }
        // Eerst afgerond, dan terugkerend, dan voortgang; binnen elk deel op titel.
        entries.sort_by_key(|e| (e.finished_on.is_none(), e.recurring_done.is_empty(), e.title.to_lowercase()));
        let week = from.iso_week().week();
        let text = week_text(week, from, to, &entries);
        Ok(WeekSummary { from: f, to: t, week, entries, text })
    }

    // ---------- notities ----------

    pub fn add_note(&self, item_id: i64, text: &str, source: &str) -> Result<Note> {
        self.get_item(item_id)?;
        let text = text.trim();
        if text.is_empty() {
            bail!("notitie is leeg");
        }
        self.conn.execute(
            "INSERT INTO notes (item_id, text, written_on, source) VALUES (?1, ?2, ?3, ?4)",
            params![item_id, text, iso(self.today()), source],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(self.load_notes(item_id)?.into_iter().find(|n| n.id == id).expect("net ingevoegd"))
    }

    pub fn delete_note(&self, note_id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM notes WHERE id = ?1", [note_id])?;
        Ok(())
    }

    // ---------- inbox ----------

    /// Zet voorstellen in de Inbox. Er verandert niets aan de lijst tot ze zijn goedgekeurd.
    pub fn propose(&self, source: &str, kinds: Vec<ProposalKind>) -> Result<Vec<Proposal>> {
        let now = Local::now().format("%Y-%m-%d %H:%M").to_string();
        let mut out = vec![];
        for mut k in kinds {
            if let ProposalKind::Item { labels, group, .. } = &mut k {
                if let Some(g) = group.take() {
                    let g = g.trim().to_string();
                    if !g.is_empty() && !g.eq_ignore_ascii_case(OVERVIEW) && !labels.iter().any(|l| l.eq_ignore_ascii_case(&g)) {
                        labels.push(g);
                    }
                }
            }
            self.check_proposal(&k)?;
            let body = serde_json::to_string(&k)?;
            self.conn.execute(
                "INSERT INTO proposals (source, created_at, body) VALUES (?1, ?2, ?3)",
                params![source.trim(), now, body],
            )?;
            out.push(Proposal { id: self.conn.last_insert_rowid(), source: source.trim().into(), created_at: now.clone(), kind: k });
        }
        Ok(out)
    }

    fn check_proposal(&self, k: &ProposalKind) -> Result<()> {
        match k {
            ProposalKind::Item { title, .. } if title.trim().is_empty() => bail!("een nieuw item heeft een titel nodig"),
            ProposalKind::Item { repeat: Some(r), .. } if !r.trim().is_empty() => parse_rule(r, self.today()).map(|_| ()),
            ProposalKind::Step { item_id, .. } | ProposalKind::Note { item_id, .. } | ProposalKind::Done { item_id, .. } => {
                self.get_item(*item_id).map(|_| ())
            }
            _ => Ok(()),
        }
    }

    pub fn proposals(&self) -> Result<Vec<Proposal>> {
        let mut st = self.conn.prepare("SELECT id, source, created_at, body FROM proposals ORDER BY id")?;
        let rows = st.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
        })?;
        let mut out = vec![];
        for row in rows {
            let (id, source, created_at, body) = row?;
            let kind: ProposalKind = serde_json::from_str(&body)?;
            out.push(Proposal { id, source, created_at, kind });
        }
        Ok(out)
    }

    /// Voert een voorstel uit, eventueel met aangepaste tekst, en haalt het uit de Inbox.
    pub fn approve(&self, id: i64, edited_text: Option<&str>) -> Result<()> {
        let p = self
            .proposals()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| anyhow!("voorstel {id} bestaat niet"))?;
        let pick = |orig: &str| edited_text.map(str::to_owned).unwrap_or_else(|| orig.to_owned());
        match &p.kind {
            ProposalKind::Item { title, labels, group, repeat } => {
                let mut all = labels.clone();
                all.extend(group.clone());
                self.add_item_repeating(&pick(title), &all, repeat.as_deref())?;
            }
            ProposalKind::Step { item_id, text } => {
                self.add_step(*item_id, &pick(text), SOURCE_CLAUDE)?;
            }
            ProposalKind::Note { item_id, text } => {
                self.add_note(*item_id, &pick(text), SOURCE_CLAUDE)?;
            }
            ProposalKind::Done { item_id, step_id } => match step_id {
                Some(s) => self.set_step_done(*s, true)?,
                None => {
                    self.set_item_done(*item_id, true)?;
                }
            },
        }
        self.reject(id)
    }

    pub fn reject(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM proposals WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn approve_all(&self) -> Result<usize> {
        let ps = self.proposals()?;
        for p in &ps {
            self.approve(p.id, None)?;
        }
        Ok(ps.len())
    }
}

/// Handig voor tekstuitvoer: "11 dec" uit `YYYY-MM-DD`.
pub fn pretty_date(iso_date: &str) -> String {
    NaiveDate::parse_from_str(iso_date, "%Y-%m-%d").map(short_date).unwrap_or_else(|_| iso_date.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        let mut s = Store::open_in_memory().unwrap();
        s.set_today(NaiveDate::from_ymd_opt(2026, 12, 10).unwrap());
        s
    }

    #[test]
    fn recurring_item_rolls_forward() {
        let mut s = store();
        let it = s.add_item("Refinement agenda rondsturen elke di", &[]).unwrap();
        assert_eq!(it.title, "Refinement agenda rondsturen");
        assert_eq!(it.repeat.as_deref(), Some("elke di"));
        assert_eq!(it.next_on.as_deref(), Some("2026-12-15"));
        s.add_step(it.id, "gedaan: agenda gemaakt", SOURCE_USER).unwrap();
        // Op tijd afgerond: volgende week dinsdag, stappen weer open.
        s.set_today(NaiveDate::from_ymd_opt(2026, 12, 15).unwrap());
        let it = s.set_item_done(it.id, true).unwrap();
        assert!(!it.done);
        assert_eq!(it.next_on.as_deref(), Some("2026-12-22"));
        assert_eq!(it.last_done.as_deref(), Some("2026-12-15"));
        assert!(it.steps.iter().all(|st| !st.done));
        // Te vroeg afgerond (ma voor di): schuift naar de dinsdag daarna.
        s.set_today(NaiveDate::from_ymd_opt(2026, 12, 21).unwrap());
        let it = s.set_item_done(it.id, true).unwrap();
        assert_eq!(it.next_on.as_deref(), Some("2026-12-29"));
        // Te laat: eerstvolgende na vandaag.
        s.set_today(NaiveDate::from_ymd_opt(2027, 1, 7).unwrap());
        let it = s.set_item_done(it.id, true).unwrap();
        assert_eq!(it.next_on.as_deref(), Some("2027-01-12"));
        assert_eq!(s.recurring_due(7).unwrap().len(), 1);
        // Herhaling weg: gewoon item.
        let it = s.set_repeat(it.id, None).unwrap();
        assert!(it.repeat.is_none() && it.next_on.is_none());
        assert!(s.set_item_done(it.id, true).unwrap().done);
        assert!(s.set_repeat(it.id, Some("af en toe")).is_err());
    }

    #[test]
    fn biweekly_and_proposals() {
        let s = store();
        let p = s
            .propose("Chat", vec![ProposalKind::Item { title: "Sprint review".into(), labels: vec![], group: None, repeat: Some("elke 2 weken vr".into()) }])
            .unwrap();
        s.approve(p[0].id, None).unwrap();
        let it = s.list_items(None, false).unwrap().pop().unwrap();
        assert_eq!(it.next_on.as_deref(), Some("2026-12-11"));
        let it = s.set_item_done(it.id, true).unwrap();
        assert_eq!(it.next_on.as_deref(), Some("2026-12-25"));
        assert!(s.propose("Chat", vec![ProposalKind::Item { title: "x".into(), labels: vec![], group: None, repeat: Some("soms".into()) }]).is_err());
    }

    #[test]
    fn week_summary_collects_done_work() {
        let mut s = store(); // do 10 dec, week 50 (7 t/m 13 dec)
        let a = s.add_item("Iconen", &["Klant".into()]).unwrap();
        s.add_step(a.id, "gedaan: voorstel gedeeld", SOURCE_USER).unwrap();
        s.set_item_done(a.id, true).unwrap();
        let b = s.add_item("Nieuwsbrief", &[]).unwrap();
        s.add_step(b.id, "gedaan: eerste versie", SOURCE_USER).unwrap();
        s.add_step(b.id, "Versturen vr", SOURCE_USER).unwrap();
        let r = s.add_item("Agenda rondsturen elke werkdag", &[]).unwrap();
        s.add_step(r.id, "gedaan: agenda gemaakt", SOURCE_USER).unwrap();
        s.set_item_done(r.id, true).unwrap();
        s.set_today(NaiveDate::from_ymd_opt(2026, 12, 11).unwrap());
        s.set_item_done(r.id, true).unwrap();
        s.add_item("Niets mee gedaan", &[]).unwrap();

        let w = s.week_summary(NaiveDate::from_ymd_opt(2026, 12, 13).unwrap()).unwrap();
        assert_eq!((w.from.as_str(), w.to.as_str(), w.week), ("2026-12-07", "2026-12-13", 50));
        assert_eq!(w.entries.len(), 3);
        assert_eq!(w.entries[0].title, "Iconen");
        assert_eq!(w.entries[1].recurring_done.len(), 2);
        assert_eq!(w.entries[1].steps_done.len(), 1, "stap van de eerste keer blijft bewaard");
        assert!(w.text.contains("Afgerond\n- Iconen [Klant]\n  - voorstel gedeeld"), "{}", w.text);
        assert!(w.text.contains("Agenda rondsturen (2×)"), "{}", w.text);
        assert!(w.text.contains("Voortgang\n- Nieuwsbrief\n  - eerste versie"), "{}", w.text);
        assert!(!w.text.contains("Versturen"));
        let vorige = s.week_summary(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()).unwrap();
        assert!(vorige.entries.is_empty());
        assert!(vorige.text.contains("Niets afgevinkt"));
    }

    #[test]
    fn items_steps_notes() {
        let s = store();
        let it = s.add_item("Software security excel", &[]).unwrap();
        s.add_step(it.id, "gedaan: reminder gestuurd", SOURCE_USER).unwrap();
        let st = s.add_step(it.id, "Weer reminder sturen 11 dec", SOURCE_USER).unwrap();
        assert_eq!(st.due.as_deref(), Some("2026-12-11"));
        s.add_note(it.id, "Beide gaan het doen", SOURCE_USER).unwrap();
        let it = s.get_item(it.id).unwrap();
        assert_eq!(it.steps.len(), 2);
        assert!(it.steps[0].done);
        assert_eq!(it.steps[0].done_on.as_deref(), Some("2026-12-10"));
        assert_eq!(it.notes[0].written_on, "2026-12-10");
        assert_eq!(s.upcoming(7).unwrap().len(), 1);
        assert_eq!(s.open_count().unwrap(), 1);
        assert_eq!(s.search("beide").unwrap().len(), 1);
    }

    #[test]
    fn inbox_changes_nothing_until_approved() {
        let s = store();
        let it = s.add_item("Retro", &[]).unwrap();
        let ps = s
            .propose(
                "Chat: gesprek met Sanne",
                vec![
                    ProposalKind::Step { item_id: it.id, text: "Agenda rondsturen vr".into() },
                    ProposalKind::Item { title: "Website".into(), labels: vec!["Klant".into()], group: None, repeat: None },
                    ProposalKind::Note { item_id: it.id, text: "Retro op 17 dec".into() },
                ],
            )
            .unwrap();
        assert_eq!(s.get_item(it.id).unwrap().steps.len(), 0);
        assert_eq!(s.proposals().unwrap().len(), 3);
        s.approve(ps[0].id, None).unwrap();
        s.reject(ps[1].id).unwrap();
        s.approve(ps[2].id, Some("Retro verschoven naar 18 dec")).unwrap();
        let it = s.get_item(it.id).unwrap();
        assert_eq!(it.steps[0].source, SOURCE_CLAUDE);
        assert_eq!(it.steps[0].due.as_deref(), Some("2026-12-11"));
        assert_eq!(it.notes[0].text, "Retro verschoven naar 18 dec");
        assert!(s.proposals().unwrap().is_empty());
        assert!(s.list_items(Some("Klant"), false).unwrap().is_empty());
        assert_eq!(s.list_items(Some("To Do"), false).unwrap().len(), 1);
    }

    #[test]
    fn labels_filter_and_overview_shows_all() {
        let s = store();
        let a = s.add_item("Refinement agenda", &[]).unwrap();
        let b = s.add_item("Nieuwsbrief", &["Klant".into()]).unwrap();
        s.set_label(b.id, "App", true).unwrap();
        assert_eq!(s.list_items(None, false).unwrap().len(), 2);
        assert_eq!(s.list_items(Some("klant"), false).unwrap().len(), 1);
        assert_eq!(s.get_item(b.id).unwrap().labels, vec!["Klant", "App"]);
        s.set_label(b.id, "Klant", false).unwrap();
        assert!(s.list_items(Some("Klant"), false).unwrap().is_empty());
        assert!(s.ensure_label("To Do").is_err());
        assert_eq!(s.labels().unwrap().len(), 2);
        assert_eq!(s.get_item(a.id).unwrap().labels.len(), 0);
    }

    #[test]
    fn migrates_groups_to_labels() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE groups (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE, position INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE items (id INTEGER PRIMARY KEY, group_id INTEGER NOT NULL REFERENCES groups(id), title TEXT NOT NULL,
                done INTEGER NOT NULL DEFAULT 0, done_on TEXT, created_on TEXT NOT NULL, position INTEGER NOT NULL DEFAULT 0);
             INSERT INTO groups VALUES (1, 'To Do', 1), (2, 'Klant', 2);
             INSERT INTO items (group_id, title, created_on) VALUES (1, 'Refinement', '2026-12-01'), (2, 'Nieuwsbrief', '2026-12-01');",
        )
        .unwrap();
        let s = Store::init(conn).unwrap();
        assert_eq!(s.list_items(None, false).unwrap().len(), 2);
        let sho = s.list_items(Some("Klant"), false).unwrap();
        assert_eq!(sho.len(), 1);
        assert_eq!(sho[0].title, "Nieuwsbrief");
        assert_eq!(s.labels().unwrap().iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), vec!["Klant"]);
    }

    #[test]
    fn old_style_item_proposal_becomes_label() {
        let s = store();
        let k: ProposalKind = serde_json::from_str(r#"{"kind":"item","group":"Klant","title":"Website"}"#).unwrap();
        let p = s.propose("x", vec![k]).unwrap();
        s.approve(p[0].id, None).unwrap();
        assert_eq!(s.list_items(Some("Klant"), false).unwrap().len(), 1);
    }

    #[test]
    fn proposal_for_missing_item_is_refused() {
        let s = store();
        assert!(s.propose("x", vec![ProposalKind::Note { item_id: 99, text: "a".into() }]).is_err());
    }
}

fn parse_iso(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

fn parse_rule(text: &str, today: NaiveDate) -> Result<Rule> {
    Rule::parse(text, today).ok_or_else(|| {
        anyhow!("herhaling '{text}' niet begrepen; probeer 'elke di', 'elke werkdag', 'elke 2 weken vr' of 'elke maand de 1e'")
    })
}

fn week_text(week: u32, from: NaiveDate, to: NaiveDate, entries: &[WeekEntry]) -> String {
    let tag = |e: &WeekEntry| if e.labels.is_empty() { String::new() } else { format!(" [{}]", e.labels.join(", ")) };
    let mut out = format!("Week {week} ({} – {})\n", short_date(from), short_date(to));
    if entries.is_empty() {
        out.push_str("\nNiets afgevinkt deze week.\n");
        return out;
    }
    let steps = |e: &WeekEntry, out: &mut String| {
        for s in &e.steps_done {
            out.push_str(&format!("  - {}\n", s.text));
        }
    };
    let finished: Vec<_> = entries.iter().filter(|e| e.finished_on.is_some()).collect();
    if !finished.is_empty() {
        out.push_str("\nAfgerond\n");
        for e in finished {
            out.push_str(&format!("- {}{}\n", e.title, tag(e)));
            steps(e, &mut out);
        }
    }
    let recurring: Vec<_> = entries.iter().filter(|e| e.finished_on.is_none() && !e.recurring_done.is_empty()).collect();
    if !recurring.is_empty() {
        out.push_str("\nTerugkerend\n");
        for e in recurring {
            let n = e.recurring_done.len();
            let times = if n > 1 { format!(" ({n}×)") } else { String::new() };
            out.push_str(&format!("- {}{}{}\n", e.title, times, tag(e)));
            steps(e, &mut out);
        }
    }
    let progress: Vec<_> = entries
        .iter()
        .filter(|e| e.finished_on.is_none() && e.recurring_done.is_empty() && !e.steps_done.is_empty())
        .collect();
    if !progress.is_empty() {
        out.push_str("\nVoortgang\n");
        for e in progress {
            out.push_str(&format!("- {}{}\n", e.title, tag(e)));
            steps(e, &mut out);
        }
    }
    out
}
