//! Shared domain types serialized across the API, queue, and D1 layers.

use serde::{Deserialize, Serialize};

/// Authenticated team user role within a tenant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UserRole {
    Owner,
    Admin,
    Editor,
    Viewer,
}

impl UserRole {
    pub fn from_db(s: &str) -> Self {
        match s {
            "owner" => Self::Owner,
            "admin" => Self::Admin,
            "viewer" => Self::Viewer,
            _ => Self::Editor,
        }
    }

    pub fn as_db(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Editor => "editor",
            Self::Viewer => "viewer",
        }
    }

    pub fn is_admin(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }
}

/// Organization / workspace tenant.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tenant {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub plan: String,
    pub credits: i64,
    pub role: UserRole,
}

/// Team user account.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub oidc_sub: Option<String>,
    pub email: String,
    pub name: Option<String>,
    pub is_superadmin: bool,
    pub role: UserRole,
    pub created_at: String,
    pub updated_at: String,
}

/// Effective RBAC grants for a user.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPermissions {
    pub input_read_ids: Vec<String>,
    pub output_draft_ids: Vec<String>,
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
}

impl Channel {
    pub fn from_db(s: &str) -> Option<Self> {
        match s {
            "email" => Some(Self::Email),
            "whatsapp" => Some(Self::WhatsApp),
            "whatsapp_channel" => Some(Self::WhatsAppChannel),
            _ => None,
        }
    }

    pub fn as_db(self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::WhatsApp => "whatsapp",
            Self::WhatsAppChannel => "whatsapp_channel",
        }
    }

    pub fn is_broadcast(self) -> bool {
        matches!(self, Self::WhatsAppChannel)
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
