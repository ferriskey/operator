use anyhow::{Context, anyhow};
use ferriskey_operator::{controller, scope::WatchScope};
use kube::Client;
use tracing::info;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .map_err(|_| anyhow!("a rustls crypto provider is already installed"))?;

    tracing_subscriber::fmt().init();

    let scope = WatchScope::from_env()?;
    let client = Client::try_default()
        .await
        .context("no kubernetes configuration found")?;

    info!(?scope, "ferriskey operator started");
    controller::run(client, &scope).await;
    info!("ferriskey operator stopped");

    Ok(())
}
