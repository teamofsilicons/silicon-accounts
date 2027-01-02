//! [`InterfaceGrant`]: an access token for the account management app
//! ([`crate::PROFILE_APP_ID`]) that an interface obtained for the user through verified
//! interface auth. It is the only credential the `/v1/interface-accounts/me…` routes accept:
//! first-party tokens, session cookies and tokens of other apps are refused.
//!
//! The grant is live only while all of these hold: the token family belongs to an interface
//! session of this account that is neither revoked nor expired, the interface client is active
//! and still lists the app, the session approved the app, and the account's membership in the
//! app and the app itself are active. The scopes it carries are those the token claims, the
//! family holds and the membership still grants.

use axum::extract::{FromRef, FromRequestParts};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use uuid::Uuid;

use crate::PROFILE_APP_ID;
use crate::error::{ApiError, ApiResult};
use crate::jwt::AccessClaims;
use crate::models::{Account, Scope};
use crate::repo::{organizations, tokens};
use crate::state::AppState;

/// The account an interface acts for, and what the user let it do.
#[derive(Debug, Clone)]
pub struct InterfaceGrant {
    pub account: Account,
    /// The token family of the grant.
    pub family: Uuid,
    pub scopes: Vec<Scope>,
    /// The Interface requires a date of birth and got this Carbon's when they signed in: it may
    /// read it here too. Changing it still needs the `dob` scope.
    pub shares_dob: bool,
    pub claims: AccessClaims,
}

impl<S> FromRequestParts<S> for InterfaceGrant
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> ApiResult<Self> {
        let state = AppState::from_ref(state);
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.strip_prefix("Bearer "))
            .ok_or_else(|| {
                ApiError::unauthenticated(
                    "access_token_required",
                    "Send the access token for the account management app.",
                )
            })?;
        let mut conn = state.db.acquire().await?;
        let v = tokens::verify_access_token(&mut conn, &state.keys, token, Some(PROFILE_APP_ID))
            .await?;
        let granted: Option<(Vec<String>, bool)> = sqlx::query_as(
            "select m.granted_scopes,
                    'dob'=any(s.interface_scopes) and coalesce(c.signin_config->'required_fields' ? 'dob', false)
             from interface_app_token_families f
             join interface_sessions s on s.id=f.session_id
             join interface_auth_clients c on c.interface_id=s.interface_id
             join memberships m on m.account_uuid=s.account_uuid and m.app_id=f.app_id
             join apps a on a.app_id=m.app_id
             where f.family_id=$1 and f.app_id=$2 and s.account_uuid=$3 and m.status='active'
             and a.status='active' and c.active and s.revoked_at is null and s.expires_at>now()
             and f.app_id=any(s.approved_apps) and f.app_id=any(c.app_ids)",
        )
        .bind(v.family.id)
        .bind(PROFILE_APP_ID)
        .bind(&v.account.uuid)
        .fetch_optional(&mut *conn)
        .await?;
        let (granted, shares_dob) = granted.filter(|_| v.account.is_active()).ok_or_else(|| {
            ApiError::forbidden(
                "interface_grant_required",
                "Authorize the account management app in this interface.",
            )
        })?;
        organizations::check(&mut conn, &v.account.uuid, PROFILE_APP_ID).await?;
        let scopes = v
            .claims
            .scopes()
            .into_iter()
            .filter(|s| {
                granted.iter().any(|g| g == s.as_str())
                    && v.family.scopes.iter().any(|g| g == s.as_str())
            })
            .collect();
        Ok(Self {
            account: v.account,
            family: v.family.id,
            scopes,
            shares_dob,
            claims: v.claims,
        })
    }
}

impl InterfaceGrant {
    /// 403 `insufficient_scope` unless the user granted `scope` to this interface.
    pub fn require(&self, scope: Scope) -> ApiResult<()> {
        if self.scopes.contains(&scope) {
            return Ok(());
        }
        Err(ApiError::forbidden(
            "insufficient_scope",
            format!("This operation requires {}.", scope.as_str()),
        ))
    }
}
