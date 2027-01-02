//! Profile access delegated to an interface. Every response is an app-scoped
//! view. The first-party account extractor and credential routes stay private.
use accounts_core::{
    ApiResult, AppState, PROFILE_APP_ID,
    http::{ClientMeta, IdempotencyKey, InterfaceGrant as Grant, Json},
    models::{Account, Scope},
    photo_upload,
    repo::idempotency,
    views,
};
use axum::{
    Router,
    body::Body,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
};
use serde_json::{Value, json};
use sqlx::PgConnection;

use crate::{photos, profile};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/interface-accounts/me", get(read).patch(update))
        .route("/v1/interface-accounts/me/id", post(change_id))
        .route("/v1/interface-accounts/me/photo", post(upload))
}

fn operation(grant: &Grant, name: &str) -> String {
    format!("interface-profile:{}:{name}", grant.family)
}

async fn view(grant: &Grant, conn: &mut PgConnection, account: &Account) -> ApiResult<Value> {
    let mut scopes = grant.scopes.clone();
    if grant.shares_dob && !scopes.contains(&Scope::Dob) {
        scopes.push(Scope::Dob);
    }
    Ok(serde_json::to_value(
        views::load_account_for_app(conn, account, PROFILE_APP_ID, &scopes).await?,
    )?)
}

async fn read(State(state): State<AppState>, grant: Grant) -> ApiResult<Json<Value>> {
    Ok(Json(
        view(&grant, &mut *state.db.acquire().await?, &grant.account).await?,
    ))
}

async fn update(
    State(state): State<AppState>,
    grant: Grant,
    meta: ClientMeta,
    key: IdempotencyKey,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    grant.require(Scope::ProfileWrite)?;
    for (field, scope) in [("dob", Scope::Dob), ("timezone", Scope::Timezone)] {
        if body.get(field).is_some() {
            grant.require(scope)?;
        }
    }
    idempotency::run(
        &state,
        Some(key.as_str()),
        &operation(&grant, "patch"),
        &body,
        false,
        || async {
            let mut tx = state.db.begin().await?;
            profile::apply_patch(&mut tx, &state, &grant.account, &body, &meta).await?;
            tx.commit().await?;
            Ok((StatusCode::NO_CONTENT, Value::Null))
        },
    )
    .await
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Id {
    id: String,
}

async fn change_id(
    State(state): State<AppState>,
    grant: Grant,
    meta: ClientMeta,
    key: IdempotencyKey,
    Json(body): Json<Id>,
) -> ApiResult<Response> {
    grant.require(Scope::ProfileWrite)?;
    idempotency::run(
        &state,
        Some(key.as_str()),
        &operation(&grant, "id"),
        &body,
        false,
        || async {
            let mut tx = state.db.begin().await?;
            profile::apply_id(&mut tx, &grant.account, &body.id, &meta).await?;
            tx.commit().await?;
            Ok((StatusCode::NO_CONTENT, Value::Null))
        },
    )
    .await
}

async fn upload(
    State(state): State<AppState>,
    grant: Grant,
    meta: ClientMeta,
    key: IdempotencyKey,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<Response> {
    grant.require(Scope::ProfileWrite)?;
    let upload = photo_upload::read(&headers, body, "/v1/interface-accounts/me/photo").await?;
    idempotency::run(
        &state,
        Some(key.as_str()),
        &operation(&grant, "photo"),
        &upload.fingerprint(),
        false,
        || async {
            photo_upload::count_account_upload(&state.db, &grant.account.uuid).await?;
            let mut tx = state.db.begin().await?;
            let (account, _) =
                photos::apply_upload(&mut tx, &state, &grant.account.uuid, &upload, &meta).await?;
            tx.commit().await?;
            Ok((StatusCode::CREATED, json!({"pfp_url":account.pfp_url})))
        },
    )
    .await
}
