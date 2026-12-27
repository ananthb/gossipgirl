//! Unified grant-based access control across orgs, inputs, and subscriber lists.
//!
//! Domain rules:
//! - Users are global; there is no platform-wide admin flag or tenant switcher.
//! - `org_permissions(can_admin)` grants full access to resources inside that org.
//! - `org_permissions(can_billing)` (or `can_admin`) grants billing/credits management for that org.
//! - Fine-grained grants (`input_permissions`, `output_permissions`) grant access to individual
//!   feeds or subscriber lists inside any org.
//! - `can_publish` implies `can_draft` for the same list, while `can_draft` alone never grants
//!   publish rights.

use worker::*;

use crate::helpers::json_error;
use crate::types::{Org, User, UserPermissions};

/// Authenticated global user together with their accessible orgs and unified grants.
#[derive(Clone, Debug)]
pub struct Principal {
    pub user: User,
    pub orgs: Vec<Org>,
    pub permissions: UserPermissions,
}

/// Reason an authorization check was denied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RbacError {
    OrgAdminRequired,
    OrgBillingRequired,
    InputReadDenied,
    OutputDraftDenied,
    OutputPublishDenied,
    SubscriberManageDenied,
}

impl RbacError {
    pub fn into_response(self) -> Result<Response> {
        let (code, message) = match self {
            Self::OrgAdminRequired => (
                "org_admin_required",
                "Org administrator grant is required for this action.",
            ),
            Self::OrgBillingRequired => (
                "org_billing_required",
                "Org billing grant is required for this action.",
            ),
            Self::InputReadDenied => ("forbidden", "You do not have read access to this feed."),
            Self::OutputDraftDenied => (
                "forbidden",
                "You do not have draft access to this subscriber list.",
            ),
            Self::SubscriberManageDenied => (
                "forbidden",
                "You cannot manage subscribers on this subscriber list.",
            ),
            Self::OutputPublishDenied => (
                "forbidden",
                "You do not have publish access to this subscriber list.",
            ),
        };
        json_error(code, message, 403)
    }
}

impl Principal {
    pub fn can_admin_org(&self, org_id: &str) -> bool {
        self.permissions.org_admin_ids.iter().any(|id| id == org_id)
    }

    pub fn can_bill_org(&self, org_id: &str) -> bool {
        self.can_admin_org(org_id)
            || self
                .permissions
                .org_billing_ids
                .iter()
                .any(|id| id == org_id)
    }

    pub fn is_any_org_admin(&self) -> bool {
        !self.permissions.org_admin_ids.is_empty()
    }

    pub fn can_read_input(&self, input_id: &str, org_id: &str) -> bool {
        self.can_admin_org(org_id)
            || self
                .permissions
                .input_read_ids
                .iter()
                .any(|id| id == input_id)
    }

    pub fn can_draft_output(&self, output_id: &str, org_id: &str) -> bool {
        self.can_admin_org(org_id)
            || self
                .permissions
                .output_draft_ids
                .iter()
                .any(|id| id == output_id)
            || self
                .permissions
                .output_publish_ids
                .iter()
                .any(|id| id == output_id)
    }

    pub fn can_publish_output(&self, output_id: &str, org_id: &str) -> bool {
        self.can_admin_org(org_id)
            || self
                .permissions
                .output_publish_ids
                .iter()
                .any(|id| id == output_id)
    }

    pub fn can_manage_subscribers(&self, output_id: &str, org_id: &str) -> bool {
        self.can_admin_org(org_id)
            || self
                .permissions
                .subscriber_manage_ids
                .iter()
                .any(|id| id == output_id)
    }

    pub fn require_org_admin(&self, org_id: &str) -> std::result::Result<(), RbacError> {
        if self.can_admin_org(org_id) {
            Ok(())
        } else {
            Err(RbacError::OrgAdminRequired)
        }
    }

    pub fn require_org_billing(&self, org_id: &str) -> std::result::Result<(), RbacError> {
        if self.can_bill_org(org_id) {
            Ok(())
        } else {
            Err(RbacError::OrgBillingRequired)
        }
    }

    pub fn require_input_read(
        &self,
        input_id: &str,
        org_id: &str,
    ) -> std::result::Result<(), RbacError> {
        if self.can_read_input(input_id, org_id) {
            Ok(())
        } else {
            Err(RbacError::InputReadDenied)
        }
    }

    pub fn require_output_draft(
        &self,
        output_id: &str,
        org_id: &str,
    ) -> std::result::Result<(), RbacError> {
        if self.can_draft_output(output_id, org_id) {
            Ok(())
        } else {
            Err(RbacError::OutputDraftDenied)
        }
    }

    pub fn require_output_publish(
        &self,
        output_id: &str,
        org_id: &str,
    ) -> std::result::Result<(), RbacError> {
        if self.can_publish_output(output_id, org_id) {
            Ok(())
        } else {
            Err(RbacError::OutputPublishDenied)
        }
    }
}

#[cfg(test)]
pub fn build_principal(user: User, permissions: UserPermissions) -> Principal {
    Principal {
        user,
        orgs: Vec::new(),
        permissions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_user() -> User {
        User {
            id: "u1".to_string(),
            oidc_sub: None,
            email: "editor@example.com".to_string(),
            name: Some("Editor".to_string()),
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn org_admin_is_scoped_to_granted_org_only() {
        let p = build_principal(
            sample_user(),
            UserPermissions {
                org_admin_ids: vec!["org-a".to_string()],
                ..UserPermissions::default()
            },
        );
        assert!(p.require_org_admin("org-a").is_ok());
        assert!(p.require_org_billing("org-a").is_ok());
        assert!(p.require_input_read("any-in", "org-a").is_ok());
        assert!(p.require_output_publish("any-out", "org-a").is_ok());
        assert!(p.can_manage_subscribers("any-out", "org-a"));

        assert_eq!(
            p.require_org_admin("org-b"),
            Err(RbacError::OrgAdminRequired)
        );
        assert_eq!(
            p.require_org_billing("org-b"),
            Err(RbacError::OrgBillingRequired)
        );
        assert_eq!(
            p.require_output_draft("other-out", "org-b"),
            Err(RbacError::OutputDraftDenied)
        );
    }

    #[test]
    fn billing_grant_allows_billing_without_admin() {
        let p = build_principal(
            sample_user(),
            UserPermissions {
                org_billing_ids: vec!["org-a".to_string()],
                ..UserPermissions::default()
            },
        );
        assert!(p.require_org_billing("org-a").is_ok());
        assert_eq!(
            p.require_org_admin("org-a"),
            Err(RbacError::OrgAdminRequired)
        );
    }

    #[test]
    fn editor_with_draft_only_cannot_publish_or_read_ungranted_inputs() {
        let p = build_principal(
            sample_user(),
            UserPermissions {
                input_read_ids: vec!["in-a".to_string()],
                output_draft_ids: vec!["out-a".to_string()],
                ..UserPermissions::default()
            },
        );
        assert_eq!(
            p.require_org_admin("org-a"),
            Err(RbacError::OrgAdminRequired)
        );
        assert!(p.require_input_read("in-a", "org-a").is_ok());
        assert_eq!(
            p.require_input_read("in-b", "org-a"),
            Err(RbacError::InputReadDenied)
        );
        assert!(p.require_output_draft("out-a", "org-a").is_ok());
        assert_eq!(
            p.require_output_publish("out-a", "org-a"),
            Err(RbacError::OutputPublishDenied)
        );
    }

    #[test]
    fn publish_permission_implies_draft_for_same_output_only() {
        let p = build_principal(
            sample_user(),
            UserPermissions {
                output_publish_ids: vec!["out-pub".to_string()],
                ..UserPermissions::default()
            },
        );
        assert!(p.require_output_publish("out-pub", "org-a").is_ok());
        assert!(!p.can_manage_subscribers("out-pub", "org-a"));
        assert!(p.require_output_draft("out-pub", "org-a").is_ok());
        assert_eq!(
            p.require_output_publish("out-other", "org-a"),
            Err(RbacError::OutputPublishDenied)
        );
    }
}
