//! The custodian's side for an interface, under `/v1/interface-accounts/me/silicons`.
//!
//! An interface can't use `/v1/me/silicons`: those routes take a first-party token or the
//! account site's session, and an interface holds neither. Here it acts with the access token
//! of the account management app that its user approved (`InterfaceGrant`), and only when the
//! user also granted the optional scope `silicons.manage` on the consent screen.
//!
//! | endpoint | does |
//! |---|---|
//! | `GET /v1/interface-accounts/me/silicons` | the user's Silicons (paginated) |
//! | `POST /v1/interface-accounts/me/silicons` (IDEMPOTENT) | create a Silicon with the user as custodian; the answer carries its STK once |
//! | `GET /v1/interface-accounts/me/silicons/{uuid}` | one Silicon |
//! | `PATCH /v1/interface-accounts/me/silicons/{uuid}` | display name, timezone, photo |
//! | `POST /v1/interface-accounts/me/silicons/{uuid}/stk` (IDEMPOTENT) | rotate its STK |
//! | `DELETE /v1/interface-accounts/me/silicons/{uuid}` `{"confirm"}` | delete it |
//!
//! Bodies, answers and errors are those of the matching `/v1/me/silicons` route: each handler
//! here checks the grant and then runs that route's handler as the Carbon. Changing a Silicon's
//! id, transferring it, its photo upload and its apps stay on the account site.

use accounts_core::error::{ApiError, ApiResult};
use accounts_core::http::{
    AccountAuth, AuthVia, CarbonAuth, ClientMeta, IdempotencyKey, InterfaceGrant, Json, PageParams,
    Path, Query,
};
use accounts_core::models::{AccountKind, Scope};
use accounts_core::state::AppState;
use accounts_core::views::Page;
use axum::Router;
use axum::extract::{FromRequestParts, State};
use axum::http::request::Parts;
use axum::response::Response;
use axum::routing::{get, post};

use crate::custodian::{self, CreateBody, DeleteBody, RotateBody, UpdateBody};
use crate::views::SiliconItem;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/interface-accounts/me/silicons", get(list).post(create))
        .route(
            "/v1/interface-accounts/me/silicons/{uuid}",
            get(show).patch(update).delete(delete),
        )
        .route(
            "/v1/interface-accounts/me/silicons/{uuid}/stk",
            post(rotate_stk),
        )
}

/// The Carbon an interface manages Silicons for: a live interface grant that carries
/// `silicons.manage` (403 `insufficient_scope` without it, 403 `carbon_only` for a Silicon).
struct Custodian(CarbonAuth);

impl FromRequestParts<AppState> for Custodian {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
        let grant = InterfaceGrant::from_request_parts(parts, state).await?;
        grant.require(Scope::SiliconsManage)?;
        if grant.account.kind != AccountKind::Carbon {
            return Err(ApiError::forbidden(
                "carbon_only",
                format!(
                    "Only a Carbon is a custodian, but this interface acts for the Silicon {}.",
                    grant.account.display_id()
                ),
            ));
        }
        Ok(Self(CarbonAuth(AccountAuth {
            account: grant.account,
            via: AuthVia::Bearer {
                family_id: grant.family,
                claims: Box::new(grant.claims),
            },
        })))
    }
}

async fn list(
    state: State<AppState>,
    Custodian(me): Custodian,
    page: Query<PageParams>,
) -> ApiResult<Json<Page<SiliconItem>>> {
    custodian::list(state, me, page).await
}

async fn create(
    state: State<AppState>,
    Custodian(me): Custodian,
    meta: ClientMeta,
    key: Option<IdempotencyKey>,
    body: Json<CreateBody>,
) -> ApiResult<Response> {
    custodian::create(state, me, meta, key, body).await
}

async fn show(
    state: State<AppState>,
    Custodian(me): Custodian,
    key: Path<String>,
) -> ApiResult<Json<SiliconItem>> {
    custodian::show(state, me, key).await
}

async fn update(
    state: State<AppState>,
    Custodian(me): Custodian,
    meta: ClientMeta,
    key: Path<String>,
    body: Json<UpdateBody>,
) -> ApiResult<Json<SiliconItem>> {
    custodian::update(state, me, meta, key, body).await
}

async fn rotate_stk(
    state: State<AppState>,
    Custodian(me): Custodian,
    meta: ClientMeta,
    key: Option<IdempotencyKey>,
    silicon: Path<String>,
    body: Json<RotateBody>,
) -> ApiResult<Response> {
    custodian::rotate_stk(state, me, meta, key, silicon, body).await
}

async fn delete(
    state: State<AppState>,
    Custodian(me): Custodian,
    meta: ClientMeta,
    key: Path<String>,
    body: Json<DeleteBody>,
) -> ApiResult<Response> {
    custodian::delete(state, me, meta, key, body).await
}
