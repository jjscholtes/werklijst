#[tokio::main]
async fn main() -> anyhow::Result<()> {
    werklijst_mcp::serve_stdio(werklijst_core::Store::open_default()?).await
}
