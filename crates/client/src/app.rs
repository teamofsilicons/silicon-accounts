//! Everything an app does: token exchange, sign-in setup, user base, imports, webhooks,
//! proofs and lookups.

use std::fmt;
use std::time::Duration;

use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::client::{AccountsClient, Auth, Request, Response};
use crate::error::{ApiError, Error, Result};
use crate::jwt::{Claims, VerifyOptions, verify_access_token};
use crate::public::SLT_GRANT_TYPE;
use crate::secret::Secret;
use crate::serde_util::unwrap_key;
use crate::types::{
    AccountKind, AccountSummary, AppDetails, AppProof, AppUser, AppWebhook, ConfigHistoryEntry,
    DeliveriesQuery, DeliveryDetail, ImportInput, ImportJob, ImportOptions, ImportRowResult,
    ImportRowsQuery, Introspection, IssueAppVerification, IssueUserVerification, IssuedProof, Jwks,
    NewSubscription, Page, PageRequest, ProofRef, ProofVerification, ProofsQuery, ReplayRequest,
    ReplayResult, Subscription, SubscriptionChanges, SubscriptionTest, TokenResponse, UserInfo,
    UsersQuery, WebhookDelivery, WebhookSecret, WebhookTestResult,
};
use crate::wait::{WaitEvent, WaitOptions};

/// The largest import Silicon Accounts accepts: 50 MB (52,428,800 bytes) of request body,
/// which is the CSV file itself, or the JSON (`{"rows": […], "options": {…}}`) the rows are
/// sent as. One import also carries at most 100,000 rows. [`AppClient::start_import`]
/// refuses a larger body before sending it ([`Error::PayloadTooLarge`]).
pub const MAX_IMPORT_BYTES: usize = 50 * 1024 * 1024;

/// Most accounts Silicon Accounts looks up in one request ([`AppClient::lookup_many`] splits a
/// longer list).
const LOOKUPS_PER_REQUEST: usize = 100;

enum AppAuth {
    /// The app's own credentials (HTTP Basic).
    Credentials(Secret),
    /// A session of the Carbon who owns the app (Bearer).
    Owner(Secret),
}

/// An app talking to Silicon Accounts, either with its own credentials
/// ([`AccountsClient::as_app`]) or through its owner's session
/// ([`crate::AccountSession::app`]).
pub struct AppClient<'a> {
    client: &'a AccountsClient,
    app_id: String,
    auth: AppAuth,
}

impl fmt::Debug for AppClient<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mode = match self.auth {
            AppAuth::Credentials(_) => "app credentials",
            AppAuth::Owner(_) => "owner session",
        };
        f.debug_struct("AppClient")
            .field("app_id", &self.app_id)
            .field("auth", &mode)
            .finish_non_exhaustive()
    }
}

impl<'a> AppClient<'a> {
    pub(crate) fn with_credentials(
        client: &'a AccountsClient,
        app_id: String,
        secret: String,
    ) -> Self {
        Self {
            client,
            app_id,
            auth: AppAuth::Credentials(Secret::new(secret)),
        }
    }

    pub(crate) fn as_owner(client: &'a AccountsClient, app_id: String, token: String) -> Self {
        Self {
            client,
            app_id,
            auth: AppAuth::Owner(Secret::new(token)),
        }
    }

    /// The app id.
    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    /// The underlying client (for public calls such as [`AccountsClient::jwks`]).
    pub fn client(&self) -> &'a AccountsClient {
        self.client
    }

    /// True when acting through the owner's session rather than the app's credentials.
    pub fn is_owner_session(&self) -> bool {
        matches!(self.auth, AppAuth::Owner(_))
    }

    /// Internal Organizations bridge. Restricted server-side to this app's own credentials.
    pub async fn organization_request(
        &self,
        method: &str,
        suffix: &[&str],
        body: Option<&Value>,
        key: Option<&str>,
    ) -> Result<Value> {
        let mut path = vec!["v1", "internal", "organizations"];
        path.extend_from_slice(suffix);
        let method = Method::from_bytes(method.as_bytes()).map_err(|_| Error::InvalidInput {
            message: "Invalid HTTP method".into(),
            hint: "Use a standard HTTP method.".into(),
        })?;
        let mut request =
            Request::new(method, self.client.endpoint(&path), self.auth()).idempotency_key(key)?;
        if let Some(body) = body {
            request = request.json(body)?;
        }
        self.client.execute(request).await?.json()
    }
    /// Read only the linked identities controlled by the live actor token; never expose these in org administration.
    pub async fn organization_linked_accounts(&self, access_token: &str) -> Result<Value> {
        self.organization_request(
            "POST",
            &["linked-accounts"],
            Some(&json!({"access_token":access_token})),
            None,
        )
        .await
    }
    /// Verify a live Organizations actor token without exposing its linked identities.
    pub async fn organization_actor(&self, access_token: &str) -> Result<Value> {
        self.organization_request(
            "POST",
            &["actor"],
            Some(&json!({"access_token":access_token})),
            None,
        )
        .await
    }
    /// Update an organization identity projection with a monotonic version.
    pub async fn organization_upsert(&self, org: &str, body: &Value, key: &str) -> Result<Value> {
        self.organization_request("PUT", &[org], Some(body), Some(key))
            .await
    }
    /// Provision a work account with a stable idempotency key; secret replies are shown only to the authorized caller.
    pub async fn organization_create_account(
        &self,
        org: &str,
        body: &Value,
        key: &str,
    ) -> Result<Value> {
        self.organization_request("POST", &[org, "accounts"], Some(body), Some(key))
            .await
    }
    /// Perform an authorized work-account lifecycle action through the service bridge.
    pub async fn organization_account_action(
        &self,
        org: &str,
        uuid: &str,
        action: &str,
        body: &Value,
        key: &str,
    ) -> Result<Value> {
        self.organization_request(
            "POST",
            &[org, "accounts", uuid, action],
            Some(body),
            Some(key),
        )
        .await
    }
    /// Replace the complete effective work-account policy using a monotonic version.
    pub async fn organization_policy(
        &self,
        org: &str,
        uuid: &str,
        body: &Value,
        key: &str,
    ) -> Result<Value> {
        self.organization_request(
            "PUT",
            &[org, "accounts", uuid, "policy"],
            Some(body),
            Some(key),
        )
        .await
    }
    /// Register an invitation and return its opaque Accounts acceptance ticket.
    pub async fn organization_invitation(
        &self,
        org: &str,
        body: &Value,
        key: &str,
    ) -> Result<Value> {
        self.organization_request("POST", &[org, "invitations"], Some(body), Some(key))
            .await
    }
    /// Cancel, decline or resend an invitation with stable retry semantics.
    pub async fn organization_invitation_action(
        &self,
        org: &str,
        id: &str,
        action: &str,
        body: &Value,
        key: &str,
    ) -> Result<Value> {
        self.organization_request(
            "POST",
            &[org, "invitations", id, action],
            Some(body),
            Some(key),
        )
        .await
    }
    /// Queue private Carbon notification delivery without revealing account email addresses.
    pub async fn organization_mail(&self, org: &str, body: &Value, key: &str) -> Result<Value> {
        self.organization_request("POST", &[org, "mail"], Some(body), Some(key))
            .await
    }
    /// Read durable work-account events after an acknowledged cursor.
    pub async fn organization_events(&self, after: i64) -> Result<Value> {
        let mut url = self
            .client
            .endpoint(&["v1", "internal", "organizations", "events"]);
        url.query_pairs_mut()
            .append_pair("after", &after.to_string());
        self.client
            .execute(Request::new(Method::GET, url, self.auth()))
            .await?
            .json()
    }

    /// Private Cells-service bridge: verify a live Cells or Developer author token.
    /// The caller must use Silicon Cells' own app credentials, never a linked app secret.
    pub async fn cells_author(&self, access_token: &str) -> Result<UserInfo> {
        let request = Request::new(
            Method::POST,
            self.client.endpoint(&["v1", "internal", "cells", "author"]),
            self.auth(),
        )
        .json(&json!({"access_token":access_token}))?;
        self.client.execute(request).await?.json()
    }
    /// Privately inspect an app and its accepted authors for automatic cell creation.
    /// The supplied live author token must have authority over this app.
    pub async fn cells_app(&self, app_id: &str, author_token: &str) -> Result<Value> {
        let request = Request::new(
            Method::POST,
            self.client
                .endpoint(&["v1", "internal", "cells", "apps", app_id]),
            self.auth(),
        )
        .json(&json!({"access_token":author_token}))?;
        self.client.execute(request).await?.json()
    }

    /// Privately delegate a linked app to a cell, with proof of app authorship.
    /// Cells must independently verify cell authorship before calling this method.
    pub async fn cells_link(
        &self,
        cell_uuid: &str,
        app_id: &str,
        author_token: &str,
        callback_uri: &str,
        key: &str,
    ) -> Result<Value> {
        let request = Request::new(
            Method::PUT,
            self.client
                .endpoint(&["v1", "internal", "cells", "links", cell_uuid, app_id]),
            self.auth(),
        )
        .json(&json!({"actor_token":author_token,"callback_uri":callback_uri}))?
        .idempotency_key(Some(key))?;
        self.client.execute(request).await?.json()
    }

    /// Set or revoke a verified custom-domain callback on an existing delegation.
    /// Only Silicon Cells may call this bridge after proving DNS/TLS ownership.
    /// `generation` must increase on replacement/removal; retry with the same
    /// generation and body. The permanent callback and webhook address stay fixed.
    pub async fn cells_callback(
        &self,
        cell_uuid: &str,
        app_id: &str,
        base_callback_uri: &str,
        custom_callback_uri: Option<&str>,
        generation: i64,
        key: &str,
    ) -> Result<Value> {
        let request = Request::new(
            Method::PUT,
            self.client.endpoint(&[
                "v1", "internal", "cells", "links", cell_uuid, app_id, "callback",
            ]),
            self.auth(),
        )
        .json(&json!({"base_callback_uri":base_callback_uri,"custom_callback_uri":custom_callback_uri,"generation":generation}))?
        .idempotency_key(Some(key))?;
        self.client.execute(request).await?.json()
    }

    /// Privately unlink an app and end only the sessions issued through that cell.
    pub async fn cells_unlink(&self, cell_uuid: &str, app_id: &str) -> Result<Value> {
        let request = Request::new(
            Method::DELETE,
            self.client
                .endpoint(&["v1", "internal", "cells", "links", cell_uuid, app_id]),
            self.auth(),
        );
        self.client.execute(request).await?.json()
    }

    /// Privately exchange a PKCE authorization code, SLT or rotating refresh token.
    /// `grant` contains the ordinary grant fields, without client credentials. Reuse
    /// the same key on network retries: the sealed result avoids consuming a grant twice.
    pub async fn cells_exchange(
        &self,
        cell_uuid: &str,
        app_id: &str,
        grant: &Value,
        key: &str,
    ) -> Result<TokenResponse> {
        let request = Request::new(
            Method::POST,
            self.client.endpoint(&[
                "v1", "internal", "cells", "links", cell_uuid, app_id, "token",
            ]),
            self.auth(),
        )
        .json(grant)?
        .idempotency_key(Some(key))?;
        self.client.execute(request).await?.json()
    }

    /// Privately check a session belonging to this exact cell/app delegation.
    /// An active result includes the app-scoped account view under `account`.
    pub async fn cells_introspect(
        &self,
        cell_uuid: &str,
        app_id: &str,
        token: &str,
    ) -> Result<Value> {
        let request = Request::new(
            Method::POST,
            self.client.endpoint(&[
                "v1",
                "internal",
                "cells",
                "links",
                cell_uuid,
                app_id,
                "introspect",
            ]),
            self.auth(),
        )
        .json(&json!({"token":token}))?;
        self.client.execute(request).await?.json()
    }

    /// Privately end a cell/app session with its access or refresh token.
    pub async fn cells_revoke(&self, cell_uuid: &str, app_id: &str, token: &str) -> Result<Value> {
        let request = Request::new(
            Method::POST,
            self.client.endpoint(&[
                "v1", "internal", "cells", "links", cell_uuid, app_id, "revoke",
            ]),
            self.auth(),
        )
        .json(&json!({"token":token}))?;
        self.client.execute(request).await?.json()
    }

    fn auth(&self) -> Auth<'_> {
        match &self.auth {
            AppAuth::Credentials(secret) => Auth::Basic {
                username: &self.app_id,
                password: secret.expose(),
            },
            AppAuth::Owner(token) => Auth::Bearer(token.expose()),
        }
    }

    /// Basic auth with the app's credentials, or a precise error in owner mode.
    fn credentials(&self, what: &str) -> Result<Auth<'_>> {
        match &self.auth {
            AppAuth::Credentials(secret) => Ok(Auth::Basic {
                username: &self.app_id,
                password: secret.expose(),
            }),
            AppAuth::Owner(_) => Err(Error::invalid_input(
                format!(
                    "{what} needs app {}'s own credentials (app_id + app secret); the owner's session can't do it on the app's behalf.",
                    self.app_id
                ),
                "Pass the app secret (silicon-accounts: --app-secret, ACCOUNTS_APP_SECRET, or `silicon-accounts app use <app_id> --secret-stdin`). App secrets come from Silicon Apps.",
            )),
        }
    }

    fn app_url(&self, rest: &[&str]) -> url::Url {
        let mut segments = vec!["v1", "apps", self.app_id.as_str()];
        segments.extend_from_slice(rest);
        self.client.endpoint(&segments)
    }

    fn app_url_query(&self, rest: &[&str], query: &[(&str, Option<String>)]) -> url::Url {
        let mut segments = vec!["v1", "apps", self.app_id.as_str()];
        segments.extend_from_slice(rest);
        self.client.endpoint_with_query(&segments, query)
    }

    async fn send(
        &self,
        method: Method,
        url: url::Url,
        body: Option<&Value>,
        idempotency_key: Option<&str>,
    ) -> Result<Response> {
        let mut request =
            Request::new(method, url, self.auth()).idempotency_key(idempotency_key)?;
        if let Some(body) = body {
            request = request.json(body)?;
        }
        self.client.execute(request).await
    }

    async fn get<T: DeserializeOwned>(&self, url: url::Url) -> Result<T> {
        self.client.get(url, self.auth()).await
    }

    async fn token(
        &self,
        what: &str,
        form: &[(&str, &str)],
        key: Option<&str>,
    ) -> Result<TokenResponse> {
        let auth = self.credentials(what)?;
        let request = Request::new(
            Method::POST,
            self.client.endpoint(&["v1", "oauth", "token"]),
            auth,
        )
        .form(form)
        .idempotency_key(key)?;
        self.client.execute(request).await?.json()
    }

    async fn code_grant(
        &self,
        code: &str,
        redirect_uri: &str,
        code_verifier: Option<&str>,
        key: Option<&str>,
    ) -> Result<TokenResponse> {
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code.trim()),
            ("redirect_uri", redirect_uri),
        ];
        if let Some(verifier) = code_verifier {
            form.push(("code_verifier", verifier));
        }
        self.token("Exchanging an authorization code", &form, key)
            .await
    }

    // ---- OAuth ---------------------------------------------------------------------------

    /// Exchanges an authorization code from the redirect (`?code=…&state=…`). Pass the
    /// same `redirect_uri` you sent to `/authorize`, and the PKCE verifier if you sent a
    /// challenge. Codes are single-use and live 2 minutes.
    pub async fn exchange_code(
        &self,
        code: &str,
        redirect_uri: &str,
        code_verifier: Option<&str>,
    ) -> Result<TokenResponse> {
        self.code_grant(code, redirect_uri, code_verifier, None)
            .await
    }

    /// Exchanges a Silicon's short-lived token (`slt_…`) for its tokens. This is how
    /// Silicons sign into apps: they never see your sign-in page.
    pub async fn exchange_slt(&self, slt: &str) -> Result<TokenResponse> {
        self.slt_grant(slt, None).await
    }

    /// Recover a code exchange after a lost response. Persist the same key and PKCE proof before the first request.
    pub async fn exchange_code_with_key(
        &self,
        code: &str,
        redirect_uri: &str,
        code_verifier: Option<&str>,
        key: &str,
    ) -> Result<TokenResponse> {
        self.code_grant(code, redirect_uri, code_verifier, Some(key))
            .await
    }
    /// Recover an SLT exchange after a lost response. The key is bound to this app and exact SLT.
    pub async fn exchange_slt_with_key(&self, slt: &str, key: &str) -> Result<TokenResponse> {
        self.slt_grant(slt, Some(key)).await
    }

    async fn slt_grant(&self, slt: &str, key: Option<&str>) -> Result<TokenResponse> {
        self.token(
            "Exchanging a short-lived token",
            &[("grant_type", SLT_GRANT_TYPE), ("slt", slt.trim())],
            key,
        )
        .await
    }

    /// Rotates a refresh token: store the new refresh token from the response; the old one
    /// is dead (presenting it again revokes the whole family).
    pub async fn refresh(&self, refresh_token: &str) -> Result<TokenResponse> {
        self.refresh_grant(refresh_token, None).await
    }

    /// Recoverable refresh. Persist a random key with the old refresh token before sending;
    /// reuse both after a lost reply and across instances. Store the returned tokens atomically.
    /// A replay can have `expires_in == 0`: save its successor, then refresh it with a new key.
    /// Requires an Accounts server with refresh recovery support.
    pub async fn refresh_with_key(&self, refresh_token: &str, key: &str) -> Result<TokenResponse> {
        self.refresh_grant(refresh_token, Some(key)).await
    }

    async fn refresh_grant(&self, refresh_token: &str, key: Option<&str>) -> Result<TokenResponse> {
        self.token(
            "Refreshing tokens",
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token.trim()),
            ],
            key,
        )
        .await
    }

    /// Revokes the token family of an access or refresh token issued to this app (the
    /// account gets signed out of the app).
    pub async fn revoke(&self, token: &str) -> Result<()> {
        let auth = self.credentials("Revoking a token")?;
        let request = Request::new(
            Method::POST,
            self.client.endpoint(&["v1", "oauth", "revoke"]),
            auth,
        )
        .form(&[("token", token.trim())]);
        self.client.execute(request).await.map(|_| ())
    }

    /// Asks the service whether a token of this app is active (RFC 7662).
    pub async fn introspect(&self, token: &str) -> Result<Introspection> {
        self.introspection(&[("token", token.trim())]).await
    }

    /// [`AppClient::introspect`], and who it is: for an active token,
    /// [`Introspection::account`] is what [`AppClient::lookup`] answers for its account. One
    /// request instead of two, and it does not count against the limit for lookups.
    ///
    /// A Silicon Accounts from before this call ignores the question about the account; then
    /// the account is looked up with a second request, so `account` is there either way.
    pub async fn introspect_with_account(&self, token: &str) -> Result<Introspection> {
        let mut answer = self
            .introspection(&[("token", token.trim()), ("include", "account")])
            .await?;
        if answer.active
            && answer.account.is_none()
            && let Some(uuid) = &answer.sub
        {
            answer.account = Some(self.lookup(uuid).await?);
        }
        Ok(answer)
    }

    async fn introspection(&self, form: &[(&str, &str)]) -> Result<Introspection> {
        let auth = self.credentials("Introspecting a token")?;
        let request = Request::new(
            Method::POST,
            self.client.endpoint(&["v1", "oauth", "introspect"]),
            auth,
        )
        .form(form);
        self.client.execute(request).await?.json()
    }

    /// `GET /v1/userinfo` with an access token of this app.
    pub async fn userinfo(&self, access_token: &str) -> Result<UserInfo> {
        self.client
            .get(
                self.client.endpoint(&["v1", "userinfo"]),
                Auth::Bearer(access_token.trim()),
            )
            .await
    }

    /// Verifies an access token locally (EdDSA signature, expiry, `aud == app_id`, issuer) with
    /// a JWKS you fetched with [`AccountsClient::jwks`]. No network call. Revocation is not
    /// visible locally: use [`AppClient::introspect`] when that matters.
    pub fn verify_access_token_locally(&self, jwks: &Jwks, access_token: &str) -> Result<Claims> {
        verify_access_token(jwks, access_token, &VerifyOptions::for_app(&self.app_id))
    }

    // ---- the app and its sign-in setup ----------------------------------------------------

    /// `GET /v1/apps/{app_id}`.
    pub async fn app(&self) -> Result<AppDetails> {
        self.get(self.app_url(&[])).await
    }

    /// `PATCH /v1/apps/{app_id}/signin-config`: deep-merges `patch` into the sign-in setup
    /// (arrays replace). Pass `expected_version` (from [`AppDetails::config_version`]) to
    /// fail with `config_version_conflict` instead of overwriting someone else's change.
    /// Secrets go in `{"google":{"client_secret":"…"}}` / `{"apple":{"private_key":"…"}}`.
    pub async fn update_signin_config<P: Serialize + ?Sized>(
        &self,
        patch: &P,
        expected_version: Option<i64>,
        idempotency_key: Option<&str>,
    ) -> Result<AppDetails> {
        let mut body = serde_json::to_value(patch).map_err(|e| {
            Error::invalid_input(
                format!("The sign-in config patch is not valid JSON data: {e}."),
                "Pass a JSON object.",
            )
        })?;
        let Value::Object(map) = &mut body else {
            return Err(Error::invalid_input(
                "The sign-in config patch must be a JSON object, e.g. {\"methods\":{\"google\":true}}.",
                "Wrap the settings you want to change in an object.",
            ));
        };
        if let Some(version) = expected_version {
            map.insert("expected_version".to_owned(), json!(version));
        }
        let response = self
            .send(
                Method::PATCH,
                self.app_url(&["signin-config"]),
                Some(&body),
                idempotency_key,
            )
            .await?;
        response.json()
    }

    /// `GET /v1/apps/{app_id}/signin-config/history`.
    pub async fn signin_config_history(
        &self,
        page: &PageRequest,
    ) -> Result<Page<ConfigHistoryEntry>> {
        let url = self.app_url_query(
            &["signin-config", "history"],
            &[
                ("limit", page.limit.map(|l| l.to_string())),
                ("cursor", page.cursor.clone()),
            ],
        );
        self.client.get_page(url, self.auth()).await
    }

    // ---- user base ------------------------------------------------------------------------

    /// `GET /v1/apps/{app_id}/users`.
    pub async fn users(&self, query: &UsersQuery) -> Result<Page<AppUser>> {
        let url = self.app_url_query(
            &["users"],
            &[
                ("q", query.q.clone()),
                ("status", query.status.clone()),
                ("kind", query.kind.clone()),
                ("source", query.source.clone()),
                ("limit", query.limit.map(|l| l.to_string())),
                ("cursor", query.cursor.clone()),
            ],
        );
        self.client.get_page(url, self.auth()).await
    }

    /// `GET /v1/apps/{app_id}/users/{uuid}` (with the last 20 sign-ins).
    pub async fn user(&self, uuid: &str) -> Result<AppUser> {
        let response = self
            .send(
                Method::GET,
                self.app_url(&["users", uuid.trim()]),
                None,
                None,
            )
            .await?;
        response.json_from(unwrap_key(response.value()?, "user"))
    }

    // ---- imports --------------------------------------------------------------------------

    /// `POST /v1/apps/{app_id}/imports`: starts a background import of existing users. Each
    /// row is matched to the account that has its email or phone; otherwise an unclaimed
    /// Carbon is created (no email or SMS is sent). Pass an idempotency key so a retried
    /// upload never creates a second job.
    ///
    /// An import whose request body (the CSV itself, or the JSON the rows are sent as) is
    /// over [`MAX_IMPORT_BYTES`] is refused here with [`Error::PayloadTooLarge`] and nothing
    /// is sent: the service would refuse it anyway, often before the upload finishes.
    pub async fn start_import(
        &self,
        input: &ImportInput,
        options: &ImportOptions,
        idempotency_key: Option<&str>,
    ) -> Result<ImportJob> {
        let request = match input {
            ImportInput::Csv(bytes) => {
                let mut query = vec![
                    (
                        "ignore_unknown_columns",
                        Some(options.ignore_unknown_columns.to_string()),
                    ),
                    ("dry_run", Some(options.dry_run.to_string())),
                    ("update_existing", Some(options.update_existing.to_string())),
                ];
                if let Some(country) = &options.default_country {
                    query.push(("default_country", Some(country.clone())));
                }
                let url = self.app_url_query(&["imports"], &query);
                Request::new(Method::POST, url, self.auth())
                    .raw(bytes.clone(), "text/csv")
                    .idempotency_key(idempotency_key)?
                    .timeout(Duration::from_secs(300))
            }
            ImportInput::Rows(rows) => {
                let body = json!({ "rows": rows, "options": options });
                Request::new(Method::POST, self.app_url(&["imports"]), self.auth())
                    .json(&body)?
                    .idempotency_key(idempotency_key)?
                    .timeout(Duration::from_secs(300))
            }
            ImportInput::Json(rows) => {
                let body = json!({ "rows": rows, "options": options });
                Request::new(Method::POST, self.app_url(&["imports"]), self.auth())
                    .json(&body)?
                    .idempotency_key(idempotency_key)?
                    .timeout(Duration::from_secs(300))
            }
        };
        let size = request.body_len();
        if size > MAX_IMPORT_BYTES {
            return Err(import_too_large(input, size));
        }
        let response = self.client.execute(request).await?;
        response.json_from(unwrap_key(response.value()?, "job"))
    }

    /// `GET /v1/apps/{app_id}/imports`.
    pub async fn imports(&self, page: &PageRequest) -> Result<Page<ImportJob>> {
        let url = self.app_url_query(
            &["imports"],
            &[
                ("limit", page.limit.map(|l| l.to_string())),
                ("cursor", page.cursor.clone()),
            ],
        );
        self.client.get_page(url, self.auth()).await
    }

    /// `GET /v1/apps/{app_id}/imports/{job_id}`.
    pub async fn import_job(&self, job_id: &str) -> Result<ImportJob> {
        let response = self
            .send(
                Method::GET,
                self.app_url(&["imports", job_id.trim()]),
                None,
                None,
            )
            .await?;
        response.json_from(unwrap_key(response.value()?, "job"))
    }

    /// `GET /v1/apps/{app_id}/imports/{job_id}/rows`: per-row outcomes, filtered by outcome,
    /// by message level (`error`, `warning`, `info`) or by message code (`id_conflict`…).
    pub async fn import_rows(
        &self,
        job_id: &str,
        query: &ImportRowsQuery,
    ) -> Result<Page<ImportRowResult>> {
        let url = self.app_url_query(
            &["imports", job_id.trim(), "rows"],
            &[
                ("outcome", query.outcome.clone()),
                ("level", query.level.clone()),
                ("code", query.code.clone()),
                ("limit", query.limit.map(|l| l.to_string())),
                ("cursor", query.cursor.clone()),
            ],
        );
        self.client.get_page(url, self.auth()).await
    }

    /// Polls an import job every `poll` until it is `completed` or `failed`.
    pub async fn wait_for_import(&self, job_id: &str, poll: Duration) -> Result<ImportJob> {
        self.wait_for_import_with(job_id, &WaitOptions::fixed(poll), |_| {})
            .await
    }

    /// Polls an import job until it finishes, calling `on_event` after every poll (use it
    /// to show progress). Transient network errors are retried; a timeout ends with
    /// [`Error::TimedOut`] while the job keeps running on the service.
    pub async fn wait_for_import_with(
        &self,
        job_id: &str,
        options: &WaitOptions,
        mut on_event: impl FnMut(WaitEvent<'_, ImportJob>),
    ) -> Result<ImportJob> {
        let started = tokio::time::Instant::now();
        let mut interval = options.initial_interval;
        loop {
            match self.import_job(job_id).await {
                Ok(job) => {
                    on_event(WaitEvent::Polled(&job));
                    if job.is_finished() {
                        return Ok(job);
                    }
                }
                Err(error) if crate::wait::is_transient(&error) => {
                    on_event(WaitEvent::TransientError {
                        error: &error,
                        retry_in: interval,
                    });
                }
                Err(error) => return Err(error),
            }
            if let Some(timeout) = options.timeout
                && started.elapsed() + interval > timeout
            {
                return Err(Error::TimedOut {
                    message: format!(
                        "Import job {job_id} is still running after {}s.",
                        started.elapsed().as_secs()
                    ),
                    hint: format!(
                        "It keeps running on the service; check it with `silicon-accounts app import status {job_id}`."
                    ),
                });
            }
            tokio::time::sleep(interval).await;
            interval = options.next_interval(interval);
        }
    }

    // ---- webhooks -------------------------------------------------------------------------

    /// `PUT /v1/apps/{app_id}/webhook`: sets the endpoint. When the app has no signing secret
    /// yet (the first time, or after [`AppClient::remove_webhook`]) one is generated and
    /// returned once in [`AppWebhook::secret`]; saving the endpoint again, to the same URL or
    /// another, keeps the secret (`secret` is `None`) and the chosen updates. Replace the secret
    /// with [`AppClient::rotate_webhook_secret`]. With an idempotency key, a retry within 10
    /// minutes returns the same answer.
    pub async fn set_webhook(
        &self,
        url: &str,
        idempotency_key: Option<&str>,
    ) -> Result<AppWebhook> {
        let body = json!({ "url": url.trim() });
        self.send(
            Method::PUT,
            self.app_url(&["webhook"]),
            Some(&body),
            idempotency_key,
        )
        .await?
        .json()
    }

    /// Gets the current webhook endpoint, secret-present marker and chosen update events.
    pub async fn webhook_settings(&self) -> Result<Value> {
        self.get(self.app_url(&["webhook"])).await
    }

    /// Configures the Accounts-owned webhook with Silicon Apps update choices. Keeps the
    /// stored signing secret, like every save of the endpoint; a secret is generated (and
    /// returned once) only when none is stored. Repeating an idempotency key returns the same
    /// result.
    pub async fn set_webhook_events(
        &self,
        url: &str,
        events: &[String],
        key: Option<&str>,
    ) -> Result<AppWebhook> {
        self.send(
            Method::PUT,
            self.app_url(&["webhook"]),
            Some(&json!({"url":url,"events":events,"preserve_secret":true})),
            key,
        )
        .await?
        .json()
    }

    // ---- event subscriptions ----------------------------------------------------------

    /// `GET /v1/apps/{app_id}/subscriptions`: where the app's updates go (at most one webhook
    /// and one stream subscription).
    pub async fn subscriptions(&self) -> Result<Page<Subscription>> {
        self.get(self.app_url(&["subscriptions"])).await
    }

    /// `GET /v1/apps/{app_id}/subscriptions/{subscription_id}`.
    pub async fn subscription(&self, subscription_id: &str) -> Result<Subscription> {
        self.get(self.app_url(&["subscriptions", subscription_id.trim()]))
            .await
    }

    /// `POST /v1/apps/{app_id}/subscriptions`. A webhook subscription's answer carries its
    /// signing secret once ([`Subscription::secret`]); with an idempotency key, a retry within
    /// 10 minutes returns the same answer instead of failing with `subscription_exists`.
    pub async fn create_subscription(
        &self,
        new: &NewSubscription,
        idempotency_key: Option<&str>,
    ) -> Result<Subscription> {
        self.send(
            Method::POST,
            self.app_url(&["subscriptions"]),
            Some(&new.body()),
            idempotency_key,
        )
        .await?
        .json()
    }

    /// `PATCH /v1/apps/{app_id}/subscriptions/{subscription_id}`: change its updates, pause or
    /// resume it, or move a webhook (the signing secret stays).
    pub async fn update_subscription(
        &self,
        subscription_id: &str,
        changes: &SubscriptionChanges,
        idempotency_key: Option<&str>,
    ) -> Result<Subscription> {
        if changes.is_empty() {
            return Err(Error::invalid_input(
                "Nothing to change: set updates, status or url.",
                "For example pause it, or pick the updates it should receive.",
            ));
        }
        self.send(
            Method::PATCH,
            self.app_url(&["subscriptions", subscription_id.trim()]),
            Some(&changes.body()),
            idempotency_key,
        )
        .await?
        .json()
    }

    /// `DELETE /v1/apps/{app_id}/subscriptions/{subscription_id}`. Deleting the webhook
    /// subscription removes the app's webhook.
    pub async fn delete_subscription(&self, subscription_id: &str) -> Result<()> {
        self.send(
            Method::DELETE,
            self.app_url(&["subscriptions", subscription_id.trim()]),
            None,
            None,
        )
        .await
        .map(|_| ())
    }

    /// `POST /v1/apps/{app_id}/subscriptions/{subscription_id}/test`: queues a `ping` on it.
    pub async fn test_subscription(
        &self,
        subscription_id: &str,
        idempotency_key: Option<&str>,
    ) -> Result<SubscriptionTest> {
        self.send(
            Method::POST,
            self.app_url(&["subscriptions", subscription_id.trim(), "test"]),
            None,
            idempotency_key,
        )
        .await?
        .json()
    }

    /// Generates or replaces the webhook signing secret before or after an endpoint is set.
    /// Saving the endpoint ([`AppClient::set_webhook`], [`AppClient::set_webhook_events`])
    /// keeps it.
    pub async fn generate_webhook_secret(&self, key: Option<&str>) -> Result<WebhookSecret> {
        self.send(
            Method::POST,
            self.app_url(&["webhook", "generate-secret"]),
            Some(&json!({})),
            key,
        )
        .await?
        .json()
    }

    /// `DELETE /v1/apps/{app_id}/webhook`.
    pub async fn remove_webhook(&self) -> Result<()> {
        self.send(Method::DELETE, self.app_url(&["webhook"]), None, None)
            .await
            .map(|_| ())
    }

    /// `POST /v1/apps/{app_id}/webhook/rotate-secret`: the old secret stops signing
    /// immediately. With an idempotency key, a retry within 10 minutes returns the same new
    /// secret instead of rotating again.
    pub async fn rotate_webhook_secret(
        &self,
        idempotency_key: Option<&str>,
    ) -> Result<WebhookSecret> {
        self.send(
            Method::POST,
            self.app_url(&["webhook", "rotate-secret"]),
            None,
            idempotency_key,
        )
        .await?
        .json()
    }

    /// `POST /v1/apps/{app_id}/webhook/test`: queues a `ping` event. With an idempotency key,
    /// a retry queues no second ping.
    pub async fn test_webhook(&self, idempotency_key: Option<&str>) -> Result<WebhookTestResult> {
        let response = self
            .send(
                Method::POST,
                self.app_url(&["webhook", "test"]),
                None,
                idempotency_key,
            )
            .await?;
        Ok(serde_json::from_value(response.value()?).unwrap_or_default())
    }

    /// `GET /v1/apps/{app_id}/webhook/deliveries`.
    pub async fn deliveries(&self, query: &DeliveriesQuery) -> Result<Page<WebhookDelivery>> {
        let url = self.app_url_query(
            &["webhook", "deliveries"],
            &[
                ("status", query.status.clone()),
                ("limit", query.limit.map(|l| l.to_string())),
                ("cursor", query.cursor.clone()),
            ],
        );
        self.client.get_page(url, self.auth()).await
    }

    /// `GET /v1/apps/{app_id}/webhook/deliveries/{id}` with attempts and payload.
    pub async fn delivery(&self, delivery_id: &str) -> Result<DeliveryDetail> {
        self.get(self.app_url(&["webhook", "deliveries", delivery_id.trim()]))
            .await
    }

    /// `POST /v1/apps/{app_id}/webhook/replay`: re-queues deliveries (max 100).
    pub async fn replay(
        &self,
        request: &ReplayRequest,
        idempotency_key: Option<&str>,
    ) -> Result<ReplayResult> {
        request.check()?;
        let body = request.to_json();
        let response = self
            .send(
                Method::POST,
                self.app_url(&["webhook", "replay"]),
                Some(&body),
                idempotency_key,
            )
            .await?;
        Ok(serde_json::from_value(response.value()?).unwrap_or_default())
    }

    // ---- proofs ---------------------------------------------------------------------------

    /// `POST /v1/proofs/user-verification`: get a proof that this app may act at `receiving_app` on
    /// behalf of the account behind `subject_token` (an access token issued to this app,
    /// after the account consented in your own UI).
    pub async fn issue_user_verification(
        &self,
        request: &IssueUserVerification,
        idempotency_key: Option<&str>,
    ) -> Result<IssuedProof> {
        let auth = self.credentials("Issuing a User verification proof")?;
        let request = Request::new(
            Method::POST,
            self.client.endpoint(&["v1", "proofs", "user-verification"]),
            auth,
        )
        .json(request)?
        .idempotency_key(idempotency_key)?;
        self.client.execute(request).await?.json()
    }

    /// Issues an app verification proof for exactly one app (`request.receiving_app`). With app
    /// credentials this calls `POST /v1/proofs/app-verification`; through the owner's session it calls
    /// `POST /v1/apps/{app_id}/proofs/app-verification` (the app's App verification page). To talk to several apps,
    /// issue one proof per app: each app verifies its own.
    pub async fn issue_app_verification(
        &self,
        request: &IssueAppVerification,
        idempotency_key: Option<&str>,
    ) -> Result<IssuedProof> {
        let receiving_app = request.receiving_app.trim();
        if receiving_app.is_empty() {
            return Err(Error::invalid_input(
                "An app verification proof needs the one app that will verify it (receiving_app).",
                "Pass that app's id, e.g. remind; to talk to several apps, issue one proof per app.",
            ));
        }
        if receiving_app.contains(',') || receiving_app.chars().any(char::is_whitespace) {
            return Err(Error::invalid_input(
                format!(
                    "An app verification proof is for exactly one app, but receiving_app '{receiving_app}' names several."
                ),
                "Issue one proof per app: call issue_app_verification once for every app that should verify a proof from you.",
            ));
        }
        let mut request = request.clone();
        request.receiving_app = receiving_app.to_owned();
        let url = if self.is_owner_session() {
            self.app_url(&["proofs", "app-verification"])
        } else {
            self.client.endpoint(&["v1", "proofs", "app-verification"])
        };
        let request = Request::new(Method::POST, url, self.auth())
            .json(&request)?
            .idempotency_key(idempotency_key)?;
        self.client.execute(request).await?.json()
    }

    /// `POST /v1/proofs/refresh`: a new proof token and a rotated refresh token (reusing
    /// an old refresh token revokes the proof).
    pub async fn refresh_proof(
        &self,
        proof_refresh_token: &str,
        access_ttl_seconds: Option<u32>,
    ) -> Result<IssuedProof> {
        let auth = self.credentials("Refreshing a proof")?;
        let mut body = json!({ "proof_refresh_token": proof_refresh_token.trim() });
        if let Some(ttl) = access_ttl_seconds {
            body["access_ttl_seconds"] = json!(ttl);
        }
        let request = Request::new(
            Method::POST,
            self.client.endpoint(&["v1", "proofs", "refresh"]),
            auth,
        )
        .json(&body)?;
        self.client.execute(request).await?.json()
    }

    /// `POST /v1/proofs/verify`: is this proof token valid for this app right now?
    /// Anything else (unknown, expired, revoked, for another app, account removed…) is
    /// [`ProofVerification::Invalid`] by design.
    pub async fn verify_proof(&self, proof_token: &str) -> Result<ProofVerification> {
        let auth = self.credentials("Verifying a proof")?;
        let body = json!({ "proof_token": proof_token.trim() });
        let request = Request::new(
            Method::POST,
            self.client.endpoint(&["v1", "proofs", "verify"]),
            auth,
        )
        .json(&body)?;
        let response = self.client.execute(request).await?;
        let value = response.value()?;
        if value.get("valid").and_then(Value::as_bool) == Some(true) {
            Ok(ProofVerification::Valid(Box::new(
                response.json_from(value)?,
            )))
        } else {
            Ok(ProofVerification::Invalid)
        }
    }

    /// Revokes a proof this app issued. Through the owner's session only
    /// [`ProofRef::Id`] works (`DELETE /v1/apps/{app_id}/proofs/{id}`).
    pub async fn revoke_proof(&self, proof: &ProofRef) -> Result<()> {
        if let (AppAuth::Owner(_), ProofRef::Id(id)) = (&self.auth, proof) {
            return self
                .send(
                    Method::DELETE,
                    self.app_url(&["proofs", id.trim()]),
                    None,
                    None,
                )
                .await
                .map(|_| ());
        }
        let auth = self.credentials("Revoking a proof by token")?;
        let request = Request::new(
            Method::POST,
            self.client.endpoint(&["v1", "proofs", "revoke"]),
            auth,
        )
        .json(&proof.to_json())?;
        self.client.execute(request).await.map(|_| ())
    }

    /// `GET /v1/apps/{app_id}/proofs`: proofs this app issued.
    pub async fn proofs(&self, query: &ProofsQuery) -> Result<Page<AppProof>> {
        let url = self.app_url_query(
            &["proofs"],
            &[
                ("kind", query.kind.clone()),
                ("status", query.status.clone()),
                ("limit", query.limit.map(|l| l.to_string())),
                ("cursor", query.cursor.clone()),
            ],
        );
        self.client.get_page(url, self.auth()).await
    }

    // ---- lookup -------------------------------------------------------------------------

    /// `GET /v1/accounts/{uuid}`: the current public identity of an account.
    pub async fn lookup(&self, uuid: &str) -> Result<AccountSummary> {
        self.get(self.client.endpoint(&["v1", "accounts", uuid.trim()]))
            .await
    }

    /// `GET /v1/accounts/by-id/{id}` (current ids only).
    pub async fn lookup_by_id(&self, id: &str) -> Result<AccountSummary> {
        self.get(self.client.endpoint(&[
            "v1",
            "accounts",
            "by-id",
            &id.trim().to_ascii_lowercase(),
        ]))
        .await
    }

    /// Resolves a uuid or a `c:`/`si:` id.
    pub async fn resolve(&self, uuid_or_id: &str) -> Result<AccountSummary> {
        if AccountKind::of_id(uuid_or_id).is_some() {
            self.lookup_by_id(uuid_or_id).await
        } else {
            self.lookup(uuid_or_id).await
        }
    }

    /// Looks up any number of accounts, uuids and `c:`/`si:` ids mixed: the answers are in the
    /// order of the entries, each what [`AppClient::lookup`] or [`AppClient::lookup_by_id`]
    /// returns for that entry, so one unknown or deleted account does not fail the others. The
    /// outer error means there is no answer at all.
    ///
    /// Sends one request for every 100 entries, one after the other. Every entry counts
    /// against the limit for lookups (600 a minute for an app), also a repeated one; when fewer
    /// are left, the whole call fails with `rate_limited` and [`Error::retry_after`].
    ///
    /// A Silicon Accounts from before this call is asked for one account after the other, with
    /// the same result.
    pub async fn lookup_many<S: AsRef<str>>(
        &self,
        uuids_or_ids: &[S],
    ) -> Result<Vec<Result<AccountSummary>>> {
        let mut answers = Vec::with_capacity(uuids_or_ids.len());
        for piece in uuids_or_ids.chunks(LOOKUPS_PER_REQUEST) {
            match self.lookup_piece(piece).await {
                // The address exists for GET only: an Accounts that doesn't know this call yet.
                Err(e) if e.status() == Some(405) => {
                    return self.lookup_one_by_one(uuids_or_ids).await;
                }
                piece => answers.extend(piece?),
            }
        }
        Ok(answers)
    }

    /// `POST /v1/accounts/lookup` with up to [`LOOKUPS_PER_REQUEST`] entries.
    async fn lookup_piece<S: AsRef<str>>(
        &self,
        entries: &[S],
    ) -> Result<Vec<Result<AccountSummary>>> {
        #[derive(Deserialize)]
        struct Answers {
            items: Vec<Entry>,
        }
        #[derive(Deserialize)]
        struct Entry {
            #[serde(flatten)]
            answer: Answer,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum Answer {
            Account(AccountSummary),
            Error(EntryError),
        }
        #[derive(Deserialize)]
        struct EntryError {
            code: String,
            message: String,
            hint: Option<String>,
            details: Option<Value>,
        }

        let queries: Vec<&str> = entries.iter().map(AsRef::as_ref).collect();
        let request = Request::new(
            Method::POST,
            self.client.endpoint(&["v1", "accounts", "lookup"]),
            self.auth(),
        )
        .json(&json!({ "accounts": queries }))?
        .read_only();
        let response = self.client.execute(request).await?;
        let Answers { items } = response.json()?;
        if items.len() != entries.len() {
            return Err(response.unexpected(&format!(
                "{} answers for {} accounts",
                items.len(),
                entries.len()
            )));
        }
        Ok(items
            .into_iter()
            .map(|entry| match entry.answer {
                Answer::Account(account) => Ok(account),
                Answer::Error(e) => {
                    // The status the single lookup has for it: a broken entry or no account.
                    let status = if e.code.starts_with("invalid_") {
                        400
                    } else {
                        404
                    };
                    let mut error = ApiError::new(status, e.code, e.message);
                    error.hint = e.hint;
                    error.details = e.details;
                    Err(error.into())
                }
            })
            .collect())
    }

    /// [`AppClient::lookup_many`] with an Accounts that only knows single lookups.
    async fn lookup_one_by_one<S: AsRef<str>>(
        &self,
        entries: &[S],
    ) -> Result<Vec<Result<AccountSummary>>> {
        let mut answers = Vec::with_capacity(entries.len());
        for entry in entries {
            let entry = entry.as_ref();
            let answer = if entry.contains(':') {
                self.lookup_by_id(entry).await
            } else {
                self.lookup(entry).await
            };
            match answer {
                // About something else than this entry (credentials, limit, network, or an
                // answer that isn't from Silicon Accounts): it would be the same for the rest.
                Err(e)
                    if !matches!(e.status(), Some(400 | 404)) || e.code().starts_with("http_") =>
                {
                    return Err(e);
                }
                answer => answers.push(answer),
            }
        }
        Ok(answers)
    }
}

/// The refusal of an import whose request body is `size` bytes, over [`MAX_IMPORT_BYTES`].
fn import_too_large(input: &ImportInput, size: usize) -> Error {
    let rows = |n: usize| format!("{n} row{}", if n == 1 { "" } else { "s" });
    let body = match input {
        ImportInput::Csv(_) => "its CSV".to_owned(),
        ImportInput::Rows(list) => format!("its JSON body ({})", rows(list.len())),
        ImportInput::Json(list) => format!("its JSON body ({})", rows(list.len())),
    };
    Error::PayloadTooLarge {
        message: format!(
            "The import is over the 50 MB limit: {body} is {size} bytes ({}), and one import accepts at most {MAX_IMPORT_BYTES} bytes, so it was not uploaded.",
            megabytes(size)
        ),
        hint: "Split it into files of at most 50 MB and 100,000 rows each, and import them one after another.".to_owned(),
        details: json!({ "size_bytes": size, "limit_bytes": MAX_IMPORT_BYTES }),
    }
}

/// `size` in MB (counted like the limit, 1 MB = 1,048,576 bytes) with one decimal, rounded
/// up so that a body over the limit never reads as "50.0 MB".
fn megabytes(size: usize) -> String {
    let tenths = (size as u64).saturating_mul(10).div_ceil(1024 * 1024);
    format!("{}.{} MB", tenths / 10, tenths % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_in_megabytes_rounded_up() {
        assert_eq!(megabytes(MAX_IMPORT_BYTES), "50.0 MB");
        assert_eq!(megabytes(MAX_IMPORT_BYTES + 1), "50.1 MB");
        assert_eq!(megabytes(51 * 1024 * 1024), "51.0 MB");
        assert_eq!(megabytes(0), "0.0 MB");
    }

    #[test]
    fn an_oversized_import_says_what_why_and_how_to_fix_it() {
        let size = 51 * 1024 * 1024;
        let error = import_too_large(&ImportInput::Csv(bytes::Bytes::new()), size);
        assert_eq!(error.code(), "payload_too_large");
        assert_eq!(
            error.status(),
            None,
            "nothing was sent, so there is no HTTP status"
        );
        assert_eq!(
            error.message(),
            "The import is over the 50 MB limit: its CSV is 53477376 bytes (51.0 MB), and one import accepts at most 52428800 bytes, so it was not uploaded."
        );
        assert_eq!(
            error.hint().as_deref(),
            Some(
                "Split it into files of at most 50 MB and 100,000 rows each, and import them one after another."
            )
        );
        assert_eq!(
            error.details(),
            Some(&json!({ "size_bytes": 53_477_376, "limit_bytes": 52_428_800 }))
        );
        let one = import_too_large(&ImportInput::Json(vec![json!({})]), size);
        assert!(one.message().contains("its JSON body (1 row) is"), "{one}");
        let many = import_too_large(
            &ImportInput::Rows(vec![crate::types::ImportRow::default(); 2]),
            size,
        );
        assert!(
            many.message().contains("its JSON body (2 rows) is"),
            "{many}"
        );
    }
}
