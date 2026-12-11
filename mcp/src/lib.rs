//! MCP-server van Werklijst (stdio). AI-tools kunnen de lijst lezen en voorstellen in de Inbox zetten.
//! Er wordt nooit direct in de lijst geschreven: de gebruiker keurt voorstellen goed in de app.

use std::sync::{Arc, Mutex};

use rmcp::{
    Json, ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use werklijst_core::{Item, Label, WeekSummary, Proposal, ProposalKind, Store, Upcoming};

const INSTRUCTIONS: &str = "Werklijst is de werk-todolijst van de gebruiker. 'To Do' is het overzicht met alle items. Items kunnen labels hebben (zoals 'Klant', 'App') \
die als filter werken; een item kan meerdere labels hebben of geen. Onder een item staan stappen (taken of afgevinkte updates) en notities met een datum.\n\n\
Lezen mag altijd: list_labels, list_items, get_item, search, upcoming, week_summary, list_inbox.\n\
Schrijven gaat ALTIJD via propose: dat zet voorstellen in de Inbox, de gebruiker keurt ze goed in de app.\n\n\
Werkwijze bij een gesprek of transcriptie:\n\
1. Zoek eerst met search of list_items bij welk bestaand item een punt hoort.\n\
2. Hoort het bij een bestaand item: stel een 'step' voor (actie) of een 'note' (achtergrond, afspraak).\n\
3. Is het echt nieuw: stel een 'item' voor, met het best passende label (of geen label als niets past).\n\
4. Iets dat al gebeurd is: een step met 'gedaan: ' vooraan, bijv. 'gedaan: besproken met Sanne'.\n\
5. Een datum zet je achteraan in de steptekst: 'vr', 'morgen', '11 dec', '14-12'.\n\
6. Iets dat steeds terugkomt op vaste dagen: een 'item' met 'repeat', bijv. 'elke di', 'elke werkdag', \
'elke 2 weken vr', 'elke maand de 1e'. Een terugkerend item afvinken = deze keer afgerond; het schuift door naar next_on.\n\
Geef bij propose een korte bron mee, zoals 'Transcriptie: sprint refinement' of 'Chat: gesprek met Sanne'. \
Vraagt de gebruiker om een weeksamenvatting: gebruik week_summary en schrijf een korte, zakelijke samenvatting per thema. \
Houd stappen kort en in de stijl van de lijst (Nederlands, zakelijk, geen hoofdletters overal).";

#[derive(Clone)]
struct Werklijst {
    store: Arc<Mutex<Store>>,
    tool_router: ToolRouter<Self>,
}

#[derive(Deserialize, JsonSchema)]
struct ListItemsArgs {
    /// Alleen items met dit label, bijv. "Klant". Leeg laten (of "To Do") voor alle items.
    label: Option<String>,
    /// Ook afgevinkte items tonen. Standaard niet.
    include_done: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
struct ItemIdArgs {
    /// Nummer van het item.
    item_id: i64,
}

#[derive(Deserialize, JsonSchema)]
struct SearchArgs {
    /// Zoekt in titels, stappen en notities.
    query: String,
}

#[derive(Deserialize, JsonSchema)]
struct UpcomingArgs {
    /// Aantal dagen vooruit, standaard 7. Achterstallige stappen staan er altijd bij.
    days: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
struct WeekArgs {
    /// 0 = deze week, 1 = vorige week, enzovoort. Standaard 0.
    weeks_ago: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
struct ProposeArgs {
    /// Waar de voorstellen vandaan komen, bijv. "Transcriptie: sprint refinement".
    source: String,
    /// De voorstellen. Elk heeft een `kind`: item, step, note of done.
    proposals: Vec<ProposalKind>,
}

#[derive(Serialize, JsonSchema)]
struct ItemList {
    items: Vec<Item>,
}

#[derive(Serialize, JsonSchema)]
struct LabelList {
    labels: Vec<Label>,
    open_items_total: i64,
}

#[derive(Serialize, JsonSchema)]
struct UpcomingList {
    steps: Vec<Upcoming>,
    /// Terugkerende items die in deze periode weer aan de beurt zijn (zie next_on).
    recurring: Vec<Item>,
}

#[derive(Serialize, JsonSchema)]
struct ProposalList {
    proposals: Vec<Proposal>,
    message: String,
}

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tool_router(router = tool_router)]
impl Werklijst {
    fn new(store: Store) -> Self {
        Self { store: Arc::new(Mutex::new(store)), tool_router: Self::tool_router() }
    }

    fn with<T>(&self, f: impl FnOnce(&Store) -> anyhow::Result<T>) -> Result<T, String> {
        let store = self.store.lock().map_err(|_| "database is bezet".to_string())?;
        f(&store).map_err(err)
    }

    #[tool(description = "Alle labels met het aantal open items, plus het totaal aantal open items (het To Do-overzicht).")]
    async fn list_labels(&self) -> Result<Json<LabelList>, String> {
        self.with(|s| Ok(Json(LabelList { labels: s.labels()?, open_items_total: s.open_count()? })))
    }

    #[tool(description = "Items met hun stappen en notities, optioneel alleen met één label.")]
    async fn list_items(&self, Parameters(a): Parameters<ListItemsArgs>) -> Result<Json<ItemList>, String> {
        self.with(|s| Ok(Json(ItemList { items: s.list_items(a.label.as_deref(), a.include_done.unwrap_or(false))? })))
    }

    #[tool(description = "Eén item met alle stappen en notities.")]
    async fn get_item(&self, Parameters(a): Parameters<ItemIdArgs>) -> Result<Json<Item>, String> {
        self.with(|s| Ok(Json(s.get_item(a.item_id)?)))
    }

    #[tool(description = "Zoek items op tekst in titel, stappen en notities. Gebruik dit om het juiste item_id te vinden.")]
    async fn search(&self, Parameters(a): Parameters<SearchArgs>) -> Result<Json<ItemList>, String> {
        self.with(|s| Ok(Json(ItemList { items: s.search(&a.query)? })))
    }

    #[tool(description = "Open stappen met een datum in de komende dagen (plus achterstallige) en terugkerende items die dan aan de beurt zijn.")]
    async fn upcoming(&self, Parameters(a): Parameters<UpcomingArgs>) -> Result<Json<UpcomingList>, String> {
        self.with(|s| {
            let days = a.days.unwrap_or(7);
            Ok(Json(UpcomingList { steps: s.upcoming(days)?, recurring: s.recurring_due(days)? }))
        })
    }

    #[tool(description = "Weekoverzicht: wat er in een week (ma t/m zo) is afgerond, welke stappen zijn afgevinkt \
(updates), terugkerende items en notities. Bevat ook een kant-en-klare tekst. Gebruik dit voor een weeksamenvatting.")]
    async fn week_summary(&self, Parameters(a): Parameters<WeekArgs>) -> Result<Json<WeekSummary>, String> {
        self.with(|s| {
            let day = s.today() - chrono::Duration::weeks(a.weeks_ago.unwrap_or(0).max(0));
            Ok(Json(s.week_summary(day)?))
        })
    }

    #[tool(description = "Voorstellen die nog in de Inbox wachten op goedkeuring.")]
    async fn list_inbox(&self) -> Result<Json<ProposalList>, String> {
        self.with(|s| {
            let proposals = s.proposals()?;
            let message = format!("{} voorstel(len) wachten op goedkeuring", proposals.len());
            Ok(Json(ProposalList { proposals, message }))
        })
    }

    #[tool(description = "Zet nieuwe items, stappen, notities of afvinkingen als voorstel in de Inbox. \
Er verandert niets aan de lijst tot de gebruiker ze in de app goedkeurt. Zoek eerst het item_id op met search of list_items.")]
    async fn propose(&self, Parameters(a): Parameters<ProposeArgs>) -> Result<Json<ProposalList>, String> {
        if a.proposals.is_empty() {
            return Err("geen voorstellen meegegeven".into());
        }
        self.with(|s| {
            let proposals = s.propose(&a.source, a.proposals)?;
            let message = format!("{} voorstel(len) in de Inbox gezet. De gebruiker keurt ze goed in de Werklijst-app.", proposals.len());
            Ok(Json(ProposalList { proposals, message }))
        })
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Werklijst {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("werklijst", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

/// Start de MCP-server op stdin/stdout en wacht tot de client stopt.
pub async fn serve_stdio(store: Store) -> anyhow::Result<()> {
    let service = Werklijst::new(store).serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    Ok(())
}
