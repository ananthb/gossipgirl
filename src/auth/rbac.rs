//! Role-based and per-resource access control helpers.
//!
//! Domain rules:
//! - Admins have full access to all inputs, outputs, issues, digests, and people.
//! - Non-admins receive explicit read-only grants on inputs (`input_permissions`)
//!   and separate draft, publish and subscriber management grants on mailing lists.
//! - `can_publish` implies `can_draft` for viewing/editing readiness, while
//!   `can_draft` alone never grants publish rights.

use worker::*;

use crate::helpers::json_error;
use crate::types::{Tenant, User, UserPermissions, UserRole};

/// Authenticated team user together with active tenant and resolved per-resource permissions.
#[derive(Clone, Debug)]
pub struct Principal {
    pub user: User,
    pub tenant_id: String,
    pub tenant_role: UserRole,
    pub tenants: Vec<Tenant>,
    pub permissions: UserPermissions,
}

/// Reason an authorization check was denied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RbacError {
    AdminRequired,
    InputReadDenied,
    OutputDraftDenied,
    OutputPublishDenied,
    SubscriberManageDenied,
}

impl RbacError {
    pub fn into_response(self) -> Result<Response> {
        let (code, message) = match self {
            Self::AdminRequired => ("admin_required", "Administrator role is required."),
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
    pub fn is_admin(&self) -> bool {
        self.user.is_superadmin || self.tenant_role.is_admin()
    }

    pub fn can_read_input(&self, input_id: &str) -> bool {
        self.is_admin()
            || self
                .permissions
                .input_read_ids
                .iter()
                .any(|id| id == input_id)
    }

    pub fn can_draft_output(&self, output_id: &str) -> bool {
        self.is_admin()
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

    pub fn can_publish_output(&self, output_id: &str) -> bool {
        self.is_admin()
            || self
                .permissions
                .output_publish_ids
                .iter()
                .any(|id| id == output_id)
    }

    pub fn can_manage_subscribers(&self, output_id: &str) -> bool {
        self.is_admin()
            || self
                .permissions
                .subscriber_manage_ids
                .iter()
                .any(|id| id == output_id)
    }

    pub fn require_admin(&self) -> std::result::Result<(), RbacError> {
        if self.is_admin() {
            Ok(())
        } else {
            Err(RbacError::AdminRequired)
        }
    }

    pub fn require_input_read(&self, input_id: &str) -> std::result::Result<(), RbacError> {
        if self.can_read_input(input_id) {
            Ok(())
        } else {
            Err(RbacError::InputReadDenied)
        }
    }

    pub fn require_output_draft(&self, output_id: &str) -> std::result::Result<(), RbacError> {
        if self.can_draft_output(output_id) {
            Ok(())
        } else {
            Err(RbacError::OutputDraftDenied)
        }
    }

    pub fn require_output_publish(&self, output_id: &str) -> std::result::Result<(), RbacError> {
        if self.can_publish_output(output_id) {
            Ok(())
        } else {
            Err(RbacError::OutputPublishDenied)
        }
    }
}

/// Convenience helper constructing a principal for tests or role checks.
#[cfg(test)]
pub fn build_principal(user: User, permissions: UserPermissions) -> Principal {
    let role = user.role;
    Principal {
        user,
        tenant_id: "tenant-1".to_string(),
        tenant_role: role,
        tenants: Vec::new(),
        permissions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::UserRole;

    fn sample_user(role: UserRole) -> User {
        User {
            id: "u1".to_string(),
            oidc_sub: None,
            email: "editor@example.com".to_string(),
            name: Some("Editor".to_string()),
            is_superadmin: false,
            role,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn admin_bypasses_all_resource_checks() {
        let p = build_principal(sample_user(UserRole::Admin), UserPermissions::default());
        assert!(p.require_admin().is_ok());
        assert!(p.require_input_read("any-input").is_ok());
        assert!(p.require_output_draft("any-output").is_ok());
        assert!(p.require_output_publish("any-output").is_ok());
        assert!(p.can_manage_subscribers("any-output"));
    }

    #[test]
    fn editor_with_draft_only_cannot_publish_or_read_ungranted_inputs() {
        let p = build_principal(
            sample_user(UserRole::Editor),
            UserPermissions {
                input_read_ids: vec!["in-a".to_string()],
                output_draft_ids: vec!["out-a".to_string()],
                output_publish_ids: vec![],
                subscriber_manage_ids: vec![],
            },
        );
        assert_eq!(p.require_admin(), Err(RbacError::AdminRequired));
        assert!(p.require_input_read("in-a").is_ok());
        assert_eq!(
            p.require_input_read("in-b"),
            Err(RbacError::InputReadDenied)
        );
        assert!(p.require_output_draft("out-a").is_ok());
        assert_eq!(
            p.require_output_publish("out-a"),
            Err(RbacError::OutputPublishDenied)
        );
        assert_eq!(
            p.require_output_draft("out-b"),
            Err(RbacError::OutputDraftDenied)
        );
    }

    #[test]
    fn publish_permission_implies_draft_for_same_output_only() {
        let p = build_principal(
            sample_user(UserRole::Editor),
            UserPermissions {
                input_read_ids: vec![],
                output_draft_ids: vec![],
                output_publish_ids: vec!["out-pub".to_string()],
                subscriber_manage_ids: vec![],
            },
        );
        assert!(p.require_output_publish("out-pub").is_ok());
        assert!(!p.can_manage_subscribers("out-pub"));
        assert!(p.require_output_draft("out-pub").is_ok());
        assert_eq!(
            p.require_output_publish("out-other"),
            Err(RbacError::OutputPublishDenied)
        );
    }

    #[test]
    fn subscriber_grants_do_not_allow_sending_or_access_to_other_lists() {
        let p = build_principal(
            sample_user(UserRole::Editor),
            UserPermissions {
                subscriber_manage_ids: vec!["readers".to_string()],
                ..UserPermissions::default()
            },
        );
        assert!(p.can_manage_subscribers("readers"));
        assert!(!p.can_manage_subscribers("other"));
        assert!(!p.can_draft_output("readers"));
        assert!(!p.can_publish_output("readers"));
    }

    #[test]
    fn viewer_without_grants_is_denied_everywhere() {
        let p = build_principal(sample_user(UserRole::Viewer), UserPermissions::default());
        assert_eq!(p.require_admin(), Err(RbacError::AdminRequired));
        assert_eq!(
            p.require_input_read("in-a"),
            Err(RbacError::InputReadDenied)
        );
        assert_eq!(
            p.require_output_draft("out-a"),
            Err(RbacError::OutputDraftDenied)
        );
        assert_eq!(
            p.require_output_publish("out-a"),
            Err(RbacError::OutputPublishDenied)
        );
    }
}
