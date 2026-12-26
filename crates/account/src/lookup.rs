//! Public lookups: id availability, account by uuid, account by current id, many accounts at once.

use std::collections::HashMap;

use accounts_core::http::{
    AccountAuth, AppAuth, ClientMeta, Json, PageParams, Path, Query, paginate,
};
use accounts_core::ids::{self, AccountId};
use accounts_core::models::{Account, AccountKind, AccountStatus};
use accounts_core::repo::accounts::{self, IdAvailability};
use accounts_core::repo::rate_limit::{self, Decision, Limit};
use accounts_core::views::{LookupView, Page, lookup_views};
use accounts_core::{ApiError, ApiResult, AppState, FieldErrors};
use axum::extract::State;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use time::OffsetDateTime;

use crate::caller::Caller;
use crate::util::{clip, ts};

/// The longest input worth parsing as an id (`si:` + 30-character handle, with some slack for
/// spaces); longer inputs are reported invalid without echoing them back.
const MAX_ID_INPUT: usize = 64;

/// `GET /v1/accounts/{uuid}`, `GET /v1/accounts/by-id/{id}` and `POST /v1/accounts/lookup`
/// together: 600 lookups per minute per app, or per signed-in account; a list counts each of its
/// entries. Without a limit one caller could walk every account by guessing ids.
pub const LOOKUPS_PER_MINUTE: Limit = Limit::new(600, 60);

/// Most accounts one `POST /v1/accounts/lookup` asks for.
pub const LOOKUPS_PER_LIST: usize = 100;

/// The bucket a caller's lookups are counted in, and how messages name them.
fn lookup_bucket(caller: &Caller) -> (String, &'static str) {
    match caller {
        Caller::App(app) => (
            rate_limit::bucket("account_lookup:app", &app.app_id),
            "account lookups by this app",
        ),
        Caller::Account(auth) => (
            rate_limit::bucket("account_lookup:account", auth.uuid()),
            "account lookups by this account",
        ),
    }
}

/// Counts one lookup for the caller (429 `rate_limited` over [`LOOKUPS_PER_MINUTE`]).
async fn count_lookup(state: &AppState, caller: &Caller) -> ApiResult<()> {
    let (bucket, what) = lookup_bucket(caller);
    rate_limit::enforce_pool(&state.db, &bucket, LOOKUPS_PER_MINUTE, what).await
}

/// Counts the `n` lookups of a list, or none of them when fewer are left (429 `rate_limited`).
async fn count_list(state: &AppState, caller: &Caller, n: usize) -> ApiResult<()> {
    let (bucket, what) = lookup_bucket(caller);
    let entries = i32::try_from(n).unwrap_or(i32::MAX);
    let mut tx = state.db.begin().await?;
    let decision = rate_limit::take(&mut tx, &bucket, entries, LOOKUPS_PER_MINUTE).await?;
    tx.commit().await?;
    match decision {
        Decision::Allowed { .. } => Ok(()),
        Decision::Limited {
            retry_after_seconds,
        } => Err(ApiError::rate_limited(
            format!(
                "Too many {what}: the limit is {} per {}, and this list of {n} needs more than are left.",
                LOOKUPS_PER_MINUTE.max,
                rate_limit::describe_window(LOOKUPS_PER_MINUTE.window_seconds)
            ),
            retry_after_seconds,
        )),
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct AvailableQuery {
    id: Option<String>,
    /// Answer for a Silicon the caller is custodian of (its uuid or si:id): an id reserved for
    /// that Silicon (one of its recent ids) is `available: true, reclaimable: true`.
    #[serde(rename = "for")]
    for_account: Option<String>,
}

/// The account an availability answer is for, and how messages name it (`None` = "you").
struct Requester {
    uuid: String,
    label: Option<String>,
}

/// Whose point of view `?for=` asks for: the caller itself (its uuid or id), or a Silicon the
/// caller is custodian of. Anything else is 404 `silicon_not_found` (other Carbons' Silicons
/// are not revealed); without a session it is 401.
async fn requester_for(
    conn: &mut PgConnection,
    auth: Option<&AccountAuth>,
    target: &str,
) -> ApiResult<Requester> {
    let Some(auth) = auth else {
        return Err(ApiError::unauthenticated(
            "unauthenticated",
            format!(
                "?for={} asks whether an id is free for one of your Silicons, which needs you signed in as its custodian.",
                clip(target, 40)
            ),
        )
        .hint("Send the session cookie or an Authorization: Bearer access token, or leave out ?for= to check the id for anyone."));
    };
    let lower = target.to_lowercase();
    if target == auth.uuid() || auth.account.handle.as_deref() == Some(lower.as_str()) {
        return Ok(Requester {
            uuid: auth.uuid().to_string(),
            label: None,
        });
    }
    let found = if target.contains(':') {
        accounts::by_handle(conn, &lower).await?
    } else {
        accounts::get(conn, target).await?
    };
    match found {
        Some(a)
            if a.kind == AccountKind::Silicon
                && a.status != AccountStatus::Deleted
                && a.custodian_uuid.as_deref() == Some(auth.uuid()) =>
        {
            Ok(Requester {
                label: Some(a.display_id()),
                uuid: a.uuid,
            })
        }
        _ => Err(ApiError::not_found(
            "silicon_not_found",
            format!("You are not the custodian of a Silicon '{}'.", clip(target, 40)),
        )
        .hint("Pass the uuid or si:id of a Silicon you are custodian of (GET /v1/me/silicons), or leave out ?for= to check the id for yourself.")
        .detail("silicon", clip(target, 40))),
    }
}

/// The `GET /v1/ids/available` body: core's [`IdAvailability`] plus `suggestions`, up to three
/// available ids close to the one asked for (empty when it is available, or when the input has
/// no `c:`/`si:` prefix to tell which kind of id to suggest).
#[derive(Debug, Serialize)]
pub(crate) struct AvailabilityView {
    #[serde(flatten)]
    availability: IdAvailability,
    suggestions: Vec<String>,
}

/// The kind and handle part of an input that is not (or can't be) taken as-is.
fn suggestion_seed(input: &str) -> Option<(AccountKind, String)> {
    let lower = input.trim().to_lowercase();
    if let Some(rest) = lower.strip_prefix("c:") {
        Some((AccountKind::Carbon, rest.to_string()))
    } else {
        lower
            .strip_prefix("si:")
            .map(|rest| (AccountKind::Silicon, rest.to_string()))
    }
}

/// `GET /v1/ids/available?id=c:saket` — public, 120 requests per minute per IP. With a session,
/// an id reserved for the caller (one of its recent ids) is `available: true, reclaimable: true`.
/// A custodian adds `&for=<the Silicon's uuid or si:id>` to ask the same for one of its Silicons
/// (whose reserved ids it may take back for it).
pub(crate) async fn id_available(
    State(state): State<AppState>,
    meta: ClientMeta,
    auth: Option<AccountAuth>,
    Query(q): Query<AvailableQuery>,
) -> ApiResult<Json<AvailabilityView>> {
    rate_limit::enforce_pool(
        &state.db,
        &rate_limit::bucket("ids_available:ip", meta.ip_or_unknown()),
        rate_limit::limits::IDS_AVAILABLE_PER_IP,
        "id availability checks from this network",
    )
    .await?;
    let Some(input) = q.id else {
        return Err(ApiError::bad_request(
            "invalid_query",
            "The query parameter 'id' is required: GET /v1/ids/available?id=c:saket (a Carbon id) or ?id=si:scout (a Silicon id).",
        )
        .hint("Pass the full id including its c: or si: prefix."));
    };
    if input.chars().count() > MAX_ID_INPUT {
        return Ok(Json(AvailabilityView {
            availability: IdAvailability {
                id: clip(input.trim(), 40),
                available: false,
                reason: Some("invalid"),
                message: format!(
                    "The id is {} characters long; an id is a c: or si: prefix plus a handle of 3 to 30 characters.",
                    input.chars().count()
                ),
                reclaimable: false,
            },
            suggestions: Vec::new(),
        }));
    }
    let mut conn = state.db.acquire().await?;
    let requester = match q
        .for_account
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        None => auth.as_ref().map(|a| Requester {
            uuid: a.uuid().to_string(),
            label: None,
        }),
        Some(target) => Some(requester_for(&mut conn, auth.as_ref(), target).await?),
    };
    let availability = accounts::id_availability_for(
        &mut conn,
        &input,
        requester.as_ref().map(|r| r.uuid.as_str()),
        requester.as_ref().and_then(|r| r.label.as_deref()),
    )
    .await?;
    let suggestions = match (availability.available, suggestion_seed(&input)) {
        (false, Some((kind, seed))) if !seed.trim().is_empty() => {
            accounts::suggest_ids(&mut conn, kind, &[seed.as_str()], 3)
                .await?
                .iter()
                .map(ToString::to_string)
                .collect()
        }
        _ => Vec::new(),
    };
    Ok(Json(AvailabilityView {
        availability,
        suggestions,
    }))
}

/// What one lookup asks for.
enum Key {
    Uuid(String),
    Id(String),
}

impl Key {
    /// The uuid of `GET /v1/accounts/{uuid}`.
    fn uuid(raw: &str) -> ApiResult<Key> {
        let uuid = raw.trim();
        if ids::is_account_uuid(uuid) {
            return Ok(Key::Uuid(uuid.to_string()));
        }
        let shown = clip(uuid, 40);
        if AccountId::parse(uuid).is_ok() {
            return Err(ApiError::bad_request(
                "invalid_uuid",
                format!("'{shown}' is an id, not a uuid: this route takes the permanent uuid of an account."),
            )
            .hint(format!(
                "Look ids up with GET /v1/accounts/by-id/{}.",
                uuid.to_lowercase()
            )));
        }
        Err(ApiError::bad_request(
            "invalid_uuid",
            format!("'{shown}' is not an account uuid: use a canonical UUID such as 550e8400-e29b-41d4-a716-446655440000."),
        )
        .hint("uuids are case-sensitive; copy them exactly (for example from membership ids, which are {app_id}:{uuid})."))
    }

    /// The id of `GET /v1/accounts/by-id/{id}`.
    fn id(raw: &str) -> ApiResult<Key> {
        AccountId::parse(raw)
            .map(|id| Key::Id(id.to_string()))
            .map_err(|e| {
                let message = if raw.chars().count() > MAX_ID_INPUT {
                    format!(
                        "'{}' is not an id: ids are c: or si: plus a handle of 3 to 30 characters.",
                        clip(raw.trim(), 40)
                    )
                } else {
                    e.to_string()
                };
                ApiError::bad_request("invalid_id", message)
                    .hint(e.hint())
                    .detail("reason", e.reason())
            })
    }

    /// An entry of `POST /v1/accounts/lookup`: an id has a colon, a uuid has none.
    fn uuid_or_id(raw: &str) -> ApiResult<Key> {
        if raw.contains(':') {
            Key::id(raw)
        } else {
            Key::uuid(raw)
        }
    }
}

/// Answers every key, in order, each with its view or its own error; the outer error is a failure
/// of the whole request. All three lookups come through here, so a list can't answer an account
/// differently, or say more about it, than a single call. At most four queries however many keys:
/// the accounts, the reservations of ids nobody has now, and those of [`lookup_views`].
async fn look_up(
    state: &AppState,
    caller: &Caller,
    keys: Vec<ApiResult<Key>>,
) -> ApiResult<Vec<ApiResult<LookupView>>> {
    let (mut uuids, mut ids) = (Vec::new(), Vec::new());
    for key in keys.iter().flatten() {
        match key {
            Key::Uuid(uuid) => uuids.push(uuid.as_str()),
            Key::Id(id) => ids.push(id.as_str()),
        }
    }
    let mut conn = state.db.acquire().await?;
    let found = accounts::get_many(&mut conn, &uuids, &ids).await?;
    let by_uuid: HashMap<&str, &Account> = found.iter().map(|a| (a.uuid.as_str(), a)).collect();
    let by_id: HashMap<&str, &Account> = found
        .iter()
        .filter_map(|a| Some((a.handle.as_deref()?, a)))
        .collect();
    ids.retain(|id| !by_id.contains_key(id));
    let reserved = accounts::active_reservations(&mut conn, &ids).await?;

    let answers: Vec<ApiResult<&Account>> = keys
        .iter()
        .map(|key| match key {
            Err(e) => Err(e.clone()),
            Ok(Key::Uuid(uuid)) => match by_uuid.get(uuid.as_str()) {
                None => Err(uuid_not_found(uuid)),
                Some(a) if a.status == AccountStatus::Deleted => Err(deleted(a)),
                Some(a) => Ok(*a),
            },
            Ok(Key::Id(id)) => by_id
                .get(id.as_str())
                .copied()
                .ok_or_else(|| id_not_found(id, reserved.get(id).copied())),
        })
        .collect();
    let shown: Vec<&Account> = answers.iter().flatten().copied().collect();
    let mut views = lookup_views(&mut conn, &state.settings, caller.reader(), &shown)
        .await?
        .into_iter();
    answers
        .into_iter()
        .map(|answer| match answer {
            Ok(a) => views
                .next()
                .map(Ok)
                .ok_or_else(|| ApiError::internal(format!("no lookup view for {}", a.uuid))),
            Err(e) => Ok(Err(e)),
        })
        .collect()
}

/// [`look_up`] for one key.
async fn look_up_one(state: &AppState, caller: &Caller, key: Key) -> ApiResult<LookupView> {
    look_up(state, caller, vec![Ok(key)])
        .await?
        .pop()
        .ok_or_else(|| ApiError::internal("a lookup without an answer"))?
}

fn uuid_not_found(uuid: &str) -> ApiError {
    ApiError::not_found(
        "account_not_found",
        format!("No account has the uuid '{uuid}'."),
    )
    .hint("uuids are case-sensitive; check the value, or look the account up by its id with GET /v1/accounts/by-id/{id}.")
}

fn deleted(account: &Account) -> ApiError {
    ApiError::not_found(
        "account_deleted",
        format!(
            "The account {} was deleted{}.",
            account.uuid,
            account
                .deleted_at
                .map(|t| format!(" at {}", ts(t)))
                .unwrap_or_default()
        ),
    )
    .hint("Deleted accounts can't be looked up; remove it from your records (apps also got an account.deleted webhook).")
}

/// `reserved_until`: the id was some account's until recently.
fn id_not_found(id: &str, reserved_until: Option<OffsetDateTime>) -> ApiError {
    let hint = match reserved_until {
        Some(until) => format!(
            "{id} was some account's id until recently and is reserved for it until {}; ids change, so store and look up accounts by uuid.",
            ts(until)
        ),
        None => "Check the spelling; ids change, so store and look up accounts by uuid (GET /v1/accounts/{uuid}).".to_string(),
    };
    ApiError::not_found(
        "account_not_found",
        format!("No account currently has the id {id}."),
    )
    .hint(hint)
}

/// `GET /v1/accounts/{uuid}` — app or session (see [`LOOKUPS_PER_MINUTE`]); see [`LookupView`]
/// for what each sees. 404 for unknown and deleted accounts.
pub(crate) async fn by_uuid(
    State(state): State<AppState>,
    caller: Caller,
    Path(uuid): Path<String>,
) -> ApiResult<Json<LookupView>> {
    count_lookup(&state, &caller).await?;
    let view = look_up_one(&state, &caller, Key::uuid(&uuid)?).await?;
    tracing::debug!(caller = %caller.describe(), uuid, "account lookup");
    Ok(Json(view))
}

/// `GET /v1/accounts/by-id/{id}` — app or session (see [`LOOKUPS_PER_MINUTE`]); the same answer
/// as by uuid. Only current ids resolve.
pub(crate) async fn by_id(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> ApiResult<Json<LookupView>> {
    count_lookup(&state, &caller).await?;
    let view = look_up_one(&state, &caller, Key::id(&id)?).await?;
    tracing::debug!(caller = %caller.describe(), id, "account lookup by id");
    Ok(Json(view))
}

#[derive(Debug, Deserialize)]
pub(crate) struct LookupList {
    /// uuids and current ids, mixed.
    accounts: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct LookupAnswers {
    items: Vec<LookupAnswer>,
}

/// One entry: as it was sent, and what the single call answers for it.
#[derive(Debug, Serialize)]
struct LookupAnswer {
    query: String,
    #[serde(flatten)]
    result: LookupResult,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum LookupResult {
    Account(LookupView),
    /// The `error` object of the single call: `code`, `message`, `hint`, `details`.
    Error(Value),
}

/// `POST /v1/accounts/lookup` — app or session: up to [`LOOKUPS_PER_LIST`] uuids and current ids in
/// one call, answered in their order, each as `GET /v1/accounts/{uuid}` or
/// `GET /v1/accounts/by-id/{id}` answers it (a broken entry fails alone). Every entry counts as
/// one lookup ([`LOOKUPS_PER_MINUTE`]), also a repeated or broken one; when fewer are left, the
/// whole call is 429 and none is counted.
pub(crate) async fn many(
    State(state): State<AppState>,
    caller: Caller,
    Json(LookupList { accounts: queries }): Json<LookupList>,
) -> ApiResult<Json<LookupAnswers>> {
    if queries.is_empty() || queries.len() > LOOKUPS_PER_LIST {
        let mut fields = FieldErrors::new();
        fields.add(
            "accounts",
            format!(
                "must list 1 to {LOOKUPS_PER_LIST} uuids or ids, not {}",
                queries.len()
            ),
        );
        return Err(ApiError::validation(fields));
    }
    count_list(&state, &caller, queries.len()).await?;
    let keys = queries.iter().map(|q| Key::uuid_or_id(q)).collect();
    let answers = look_up(&state, &caller, keys).await?;
    tracing::debug!(caller = %caller.describe(), entries = queries.len(), "account lookup of a list");
    let items = queries
        .into_iter()
        .zip(answers)
        .map(|(query, answer)| LookupAnswer {
            query,
            result: match answer {
                Ok(view) => LookupResult::Account(view),
                Err(e) => LookupResult::Error(e.body()["error"].take()),
            },
        })
        .collect();
    Ok(Json(LookupAnswers { items }))
}

/// `GET /v1/accounts/{uuid}/silicons` — an app the operator trusts as a directory
/// (ACCOUNTS_PROFILE_DIRECTORY_APP_IDS) lists the Silicons of one of its own users: an active
/// account with an active membership at the app. An account's Silicons are not part of its public
/// identity, so no other app gets the list, and a trusted one only for accounts that signed in
/// to it and have not removed its access. The items are the custodian's own list
/// (`GET /v1/me/silicons`), oldest first, each as the app's lookup of that Silicon answers it.
/// One call counts as one lookup ([`LOOKUPS_PER_MINUTE`]).
pub(crate) async fn silicons(
    State(state): State<AppState>,
    app: AppAuth,
    Path(uuid): Path<String>,
    Query(page): Query<PageParams>,
) -> ApiResult<Json<Page<LookupView>>> {
    let app_id = app.app.app_id.clone();
    let caller = Caller::App(Box::new(app.app));
    count_lookup(&state, &caller).await?;
    if !state.settings.profile_directory_app_ids.contains(&app_id) {
        return Err(ApiError::forbidden(
            "directory_app_only",
            format!("'{app_id}' can't list an account's Silicons: only an app the operator trusts as a directory can."),
        )
        .hint("Look a Silicon up with GET /v1/accounts/by-id/{id}: the answer names its custodian."));
    }
    let uuid = uuid.trim();
    let limit = page.limit();
    let after: Option<i64> = page.cursor()?;
    let mut conn = state.db.acquire().await?;
    let member = sqlx::query_scalar::<_, bool>(
        "select exists(select 1 from memberships m join accounts a on a.uuid = m.account_uuid \
         where m.app_id = $1 and m.account_uuid = $2 and m.status = 'active' and a.status = 'active')",
    )
    .bind(&app_id)
    .bind(uuid)
    .fetch_one(&mut *conn)
    .await?;
    if !member {
        return Err(ApiError::not_found(
            "user_not_found",
            format!("No active account with the uuid '{}' is an active user of '{app_id}'.", clip(uuid, 40)),
        )
        .hint("An app lists the Silicons of the accounts signed in to it; one that removed its access, was only imported or was deleted has none to list. uuids are case-sensitive."));
    }
    let rows = sqlx::query_as::<_, Account>(concat!(
        "select ",
        accounts_core::account_columns!(),
        " from accounts where custodian_uuid = $1 and kind = 'silicon' and status <> 'deleted' \
          and ($2::bigint is null or number > $2) order by number limit $3"
    ))
    .bind(uuid)
    .bind(after)
    .bind(limit + 1)
    .fetch_all(&mut *conn)
    .await?;
    let page = paginate(rows, limit, |a| a.number);
    let silicons: Vec<&Account> = page.items.iter().collect();
    let items = lookup_views(&mut conn, &state.settings, caller.reader(), &silicons).await?;
    tracing::debug!(caller = %caller.describe(), uuid, "silicons of an account");
    Ok(Json(Page::new(items, page.next_cursor)))
}
