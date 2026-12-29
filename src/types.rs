//! Shared domain types serialized across the API, queue, and D1 layers.

use serde::{Deserialize, Serialize};

/// Ownership and billing container (`orgs`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Org {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub currency: String,
    pub credits_balance: i64,
    pub billing_exempt: bool,
    pub can_admin: bool,
    pub can_billing: bool,
}

/// Global authenticated user account.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub oidc_sub: Option<String>,
    pub email: String,
    pub name: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Effective unified grants for a user across orgs, inputs, and outputs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPermissions {
    #[serde(default)]
    pub org_admin_ids: Vec<String>,
    #[serde(default)]
    pub org_billing_ids: Vec<String>,
    #[serde(default)]
    pub input_read_ids: Vec<String>,
    #[serde(default)]
    pub output_draft_ids: Vec<String>,
    #[serde(default)]
    pub output_publish_ids: Vec<String>,
    #[serde(default)]
    pub subscriber_manage_ids: Vec<String>,
}

/// Supported delivery channels for Sender Accounts, Contact Endpoints, and Variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::enum_variant_names)]
pub enum Channel {
    #[serde(rename = "email")]
    Email,
    #[serde(rename = "whatsapp")]
    WhatsApp,
    #[serde(rename = "whatsapp_channel")]
    WhatsAppChannel,
    #[serde(rename = "instagram")]
    Instagram,
}

impl Channel {
    pub fn from_db(s: &str) -> Option<Self> {
        match s {
            "email" => Some(Self::Email),
            "whatsapp" => Some(Self::WhatsApp),
            "whatsapp_channel" => Some(Self::WhatsAppChannel),
            "instagram" => Some(Self::Instagram),
            _ => None,
        }
    }

    pub fn as_db(self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::WhatsApp => "whatsapp",
            Self::WhatsAppChannel => "whatsapp_channel",
            Self::Instagram => "instagram",
        }
    }

    pub fn is_broadcast(self) -> bool {
        matches!(self, Self::WhatsAppChannel | Self::Instagram)
    }
}

/// Queue message for delivering a single issue to a single endpoint or broadcast account.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendDeliveryJob {
    pub delivery_id: String,
    pub issue_id: String,
    pub output_id: String,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default = "default_email_channel")]
    pub channel: String,
    #[serde(default)]
    pub subscriber_id: String,
    #[serde(default)]
    pub endpoint_id: Option<String>,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub address: String,
}

fn default_email_channel() -> String {
    "email".to_string()
}

/// Content item pulled from a read-only input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentItem {
    pub item_key: String,
    pub title: String,
    pub url: String,
    pub published_at: Option<String>,
    pub event_date: Option<String>,
    pub summary: String,
    pub tags: Vec<String>,
    #[serde(default)]
    pub media_urls: Vec<String>,
}

/// Git provider flavor supported by `hugo_git` inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GitProvider {
    Github,
    Forgejo,
}

/// Configuration JSON stored on a `hugo_git` input row.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HugoGitConfig {
    pub provider: GitProvider,
    #[serde(default)]
    pub api_base: Option<String>,
    pub repo: String,
    #[serde(default = "default_branch")]
    pub branch: String,
    #[serde(default = "default_content_paths")]
    pub content_paths: Vec<String>,
    pub site_base_url: String,
    #[serde(default)]
    pub include_sections: Vec<String>,
}

fn default_branch() -> String {
    "main".to_string()
}

fn default_content_paths() -> Vec<String> {
    vec!["content".to_string()]
}

/// Configuration JSON stored on an `instagram_graph` input row.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstagramGraphConfig {
    #[serde(default)]
    pub ig_user_id: Option<String>,
    #[serde(default = "default_social_limit")]
    pub limit: usize,
}

/// Configuration JSON stored on a `whatsapp_inbound` input row (WABA inbound capture).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhatsAppInboundConfig {
    #[serde(default)]
    pub phone_number_id: Option<String>,
    #[serde(default)]
    pub allowed_senders: Vec<String>,
    #[serde(default = "default_social_limit")]
    pub limit: usize,
}

/// Configuration JSON stored on a `whatsapp_channel` input row (WAHA / bridge polling).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhatsAppChannelInputConfig {
    pub api_base: String,
    pub channel_id: String,
    #[serde(default = "default_social_limit")]
    pub limit: usize,
}

fn default_social_limit() -> usize {
    25
}
