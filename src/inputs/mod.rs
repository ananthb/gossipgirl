//! Read-only content inputs.

pub mod hugo_git;

use worker::*;

use crate::types::{ContentItem, HugoGitConfig};

/// Fetch content items for an input row using its JSON configuration and optional decrypted secret.
pub async fn fetch_input_items(
    kind: &str,
    config_json: &str,
    secret: Option<&str>,
) -> Result<Vec<ContentItem>> {
    match kind {
        "hugo_git" => {
            let cfg: HugoGitConfig = serde_json::from_str(config_json)
                .map_err(|e| Error::from(format!("Invalid hugo_git config: {e}")))?;
            hugo_git::fetch_items(&cfg, secret).await
        }
        other => Err(Error::from(format!("Unsupported input kind: {other}"))),
    }
}
