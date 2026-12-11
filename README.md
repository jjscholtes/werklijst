# Werklijst

Een simpele todo-app voor je werk, als Mac-app in Rust ([Tauri](https://tauri.app)), met een MCP-server zodat AI-tools zoals Claude ermee kunnen werken.

- Items met stappen eronder. Een afgevinkte stap is een update, een open stap is een vervolgactie.
- Snel invoeren: `gedaan: offerte gestuurd` is meteen afgevinkt, een datum achteraan (`vr`, `morgen`, `11 dec`) wordt de deadline.
- Notities per item, elk met de datum van die dag.
- **To Do** toont alles; labels werken als filters.
- Terugkerende items: eindig de titel met `elke di`, `elke werkdag`, `elke 2 weken vr` of `elke maand de 1e`.
- Weekoverzicht: wat je die week hebt afgerond en bijgewerkt, om te kopiëren of door Claude te laten samenvatten.
- Overal snel iets toevoegen met ⌘⇧Spatie.
- Claude zet voorstellen in een **Inbox**; niets komt in je lijst zonder jouw akkoord.

## Bouwen

Je hebt [Rust](https://rustup.rs) en de Tauri CLI nodig (`cargo install tauri-cli --version "^2" --locked`).

```sh
cargo test -p werklijst-core
cd app/src-tauri && cargo tauri build
cp -R ../../target/release/bundle/macos/Werklijst.app /Applications/
```

Je lijst staat in `~/Library/Application Support/Werklijst/werklijst.db`. Met `WERKLIJST_DB` kies je een ander bestand.

## Koppelen aan Claude

```sh
claude mcp add werklijst -- /Applications/Werklijst.app/Contents/MacOS/werklijst --mcp
```

Daarna kun je zeggen: "Ik heb net Sanne gesproken: ik moet de agenda rondsturen en Bram uitnodigen". De voorstellen komen in de Inbox van de app.

## Opbouw

- `core/`: opslag (SQLite) en het herkennen van invoer
- `mcp/`: de MCP-server
- `app/`: de Mac-app (`src-tauri/`) en het scherm (`ui/`, gewone HTML/CSS/JS)

De lettertypen (Inter, Space Grotesk, JetBrains Mono) vallen onder de SIL Open Font License.
