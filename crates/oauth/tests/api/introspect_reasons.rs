//! Every reason for which `POST /v1/oauth/introspect` answers that a token is not active, one at
//! a time: each test starts from a sign-in that is active, changes one thing, and expects exactly
//! `{"active": false}` at the next call, then takes the change back where it can and expects the
//! token to be active again (so it was that one thing).

use accounts_core::FIRST_PARTY_APP_ID;
use accounts_core::jwt::{AccessTokenInput, JwtKeys};
use accounts_core::models::{Account, AccountKind, Scope};
use accounts_core::repo::organizations::{self, Policy};
use accounts_core::repo::{accounts, memberships};
use accounts_core::test_support::{Req, TestContext, queries_of};
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::common::*;

/// One active sign-in of `account` to an app.
struct SignIn {
    ctx: TestContext,
    account: Account,
    app_id: String,
    secret: String,
    access: String,
    refresh: String,
    family: Uuid,
}

impl SignIn {
    async fn of(ctx: TestContext, account: Account) -> SignIn {
        let (app, secret) = ctx.app("briefcase").await;
        let tokens = sign_in(&ctx, &app.app_id, &secret, &account, &[Scope::Profile]).await;
        let family: Uuid = scalar(
            &ctx,
            "select id from token_families where account_uuid = $1",
            &account.uuid,
        )
        .await;
        let s = SignIn {
            account,
            app_id: app.app_id,
            secret,
            access: s(&tokens, "access_token").to_owned(),
            refresh: s(&tokens, "refresh_token").to_owned(),
            family,
            ctx,
        };
        s.active("a new sign-in").await;
        s
    }

    async fn carbon() -> SignIn {
        let ctx = TestContext::new().await;
        let account = ctx.carbon().await;
        SignIn::of(ctx, account).await
    }

    async fn ask(&self, app_id: &str, secret: &str, token: &str) -> Value {
        let r = self
            .ctx
            .call(
                router(),
                Req::post("/v1/oauth/introspect")
                    .basic(app_id, secret)
                    .form(&[("token", token)]),
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.json);
        r.json
    }

    async fn check(&self, token: &str) -> Value {
        self.ask(&self.app_id, &self.secret, token).await
    }

    /// Both tokens are active.
    async fn active(&self, when: &str) {
        for token in [&self.access, &self.refresh] {
            let answer = self.check(token).await;
            assert_eq!(answer["active"], true, "{when}: {answer}");
            assert_eq!(answer["sub"], self.account.uuid.as_str(), "{when}");
        }
    }

    /// Neither token is active, and the answer says nothing else.
    async fn inactive(&self, why: &str) {
        for token in [&self.access, &self.refresh] {
            assert_eq!(self.check(token).await, json!({"active": false}), "{why}");
        }
    }

    async fn access_inactive(&self, why: &str) {
        assert_eq!(
            self.check(&self.access).await,
            json!({"active": false}),
            "{why}"
        );
    }

    /// Changes one thing, expects both tokens to be inactive, takes it back.
    async fn only_while(&self, why: &str, change: &str, back: &str) {
        self.ctx.exec(change).await;
        self.inactive(why).await;
        self.ctx.exec(back).await;
        self.active(&format!("no longer: {why}")).await;
    }

    /// The claims of this sign-in's access token, for tokens that differ in one of them.
    fn claims(&self) -> AccessTokenInput<'_> {
        AccessTokenInput {
            account_uuid: &self.account.uuid,
            app_id: &self.app_id,
            kind: self.account.kind,
            id: self.account.id(),
            family_id: self.family,
            scope: "profile",
            ttl_seconds: 1800,
        }
    }

    async fn signed(&self, keys: &JwtKeys, input: &AccessTokenInput<'_>) -> Value {
        self.check(&keys.sign_access(input).expect("sign").0).await
    }
}

#[tokio::test]
async fn the_sign_in_ended() {
    let s = SignIn::carbon().await;
    s.only_while(
        "revoked",
        "update token_families set revoked_at = now(), revoke_reason = 'app_revoked'",
        "update token_families set revoked_at = null, revoke_reason = null",
    )
    .await;
    s.only_while(
        "past its 900 days",
        "update token_families set expires_at = now()",
        "update token_families set expires_at = now() + interval '1 day'",
    )
    .await;
}

#[tokio::test]
async fn the_account_is_not_active() {
    let s = SignIn::carbon().await;
    s.only_while(
        "unclaimed",
        "update accounts set status = 'unclaimed'",
        "update accounts set status = 'active'",
    )
    .await;
    s.only_while(
        "archived",
        "update accounts set status = 'archived', archived_at = now()",
        "update accounts set status = 'active', archived_at = null",
    )
    .await;
    s.only_while(
        "deleted, with its sign-in still there",
        "update accounts set status = 'deleted'",
        "update accounts set status = 'active'",
    )
    .await;
    // The real deletion: the row stays without an id, and every sign-in ends.
    let mut conn = s.ctx.conn().await;
    let uuid = &s.account.uuid;
    accounts::delete_account(&mut conn, &s.ctx.state.settings, uuid, uuid, true)
        .await
        .expect("delete");
    drop(conn);
    s.inactive("deleted").await;
}

#[tokio::test]
async fn a_silicon_is_not_active() {
    let ctx = TestContext::new().await;
    let custodian = ctx.carbon().await;
    let (silicon, _) = ctx.silicon(&custodian.uuid).await;
    let s = SignIn::of(ctx, silicon).await;
    s.only_while(
        "waiting for its custodian",
        "update accounts set status = 'pending_custodian' where kind = 'silicon'",
        "update accounts set status = 'active' where kind = 'silicon'",
    )
    .await;
}

#[tokio::test]
async fn the_account_is_no_longer_a_user_of_the_app() {
    let s = SignIn::carbon().await;
    s.only_while(
        "access removed",
        "update memberships set status = 'access_removed', access_removed_at = now()",
        "update memberships set status = 'active', access_removed_at = null",
    )
    .await;
    s.only_while(
        "only imported",
        "update memberships set status = 'imported'",
        "update memberships set status = 'active'",
    )
    .await;
    // The real removal ends the sign-ins too.
    let mut conn = s.ctx.conn().await;
    let uuid = &s.account.uuid;
    memberships::remove_access(&mut conn, &s.app_id, uuid, uuid)
        .await
        .expect("remove access");
    drop(conn);
    s.inactive("the account removed the app's access").await;
    s.ctx
        .exec("update token_families set revoked_at = null, revoke_reason = null")
        .await;
    s.ctx.exec("delete from memberships").await;
    s.inactive("never was a user").await;
}

#[tokio::test]
async fn the_organization_does_not_allow_the_app() {
    let ctx = TestContext::new().await;
    let work = ctx.carbon().await;
    let handle = work.id().to_owned();
    ctx.exec(
        "insert into organization_projections (org_id, name) values ('example-org', 'Example Org')",
    )
    .await;
    ctx.exec(&format!(
        "update accounts set org_id = 'example-org', handle = '{handle}.example-org'"
    ))
    .await;
    ctx.exec(&format!(
        "insert into organization_account_policies (account_uuid, version, mode) values ('{}', 1, 'everywhere')",
        work.uuid
    ))
    .await;
    let s = SignIn::of(ctx, work).await;
    let app = &s.app_id;

    for (mode, apps, extra, excluded, allowed) in [
        ("only", "", "", "", false),
        ("only", "another-app", "", "", false),
        ("only", app.as_str(), "", "", true),
        ("only", "", app.as_str(), "", true),
        ("except", app.as_str(), "", "", false),
        ("except", app.as_str(), app.as_str(), "", true),
        ("except", "another-app", "", "", true),
        ("everywhere", "", "", app.as_str(), false),
        ("everywhere", "", app.as_str(), app.as_str(), false),
        ("everywhere", "", "", "", true),
    ] {
        s.ctx
            .exec(&format!(
                "update organization_account_policies set mode = '{mode}', apps = '{{{apps}}}', extra_apps = '{{{extra}}}', excluded_apps = '{{{excluded}}}'"
            ))
            .await;
        assert_eq!(
            s.check(&s.access).await["active"],
            allowed,
            "{mode} apps={apps} extra={extra} excluded={excluded}"
        );
    }
    s.ctx
        .exec("delete from organization_account_policies")
        .await;
    s.access_inactive("a work account without a policy may use no app")
        .await;
    s.ctx
        .exec(&format!(
            "insert into organization_account_policies (account_uuid, version, mode) values ('{}', 1, 'everywhere')",
            s.account.uuid
        ))
        .await;
    s.active("allowed again").await;

    // The real change ends the sign-ins at the apps it refuses.
    let mut conn = s.ctx.conn().await;
    let policy = Policy {
        version: 2,
        mode: "everywhere".into(),
        apps: vec![],
        extra_apps: vec![],
        excluded_apps: vec![s.app_id.clone()],
    };
    organizations::update_policy(&mut conn, &s.account.uuid, &policy)
        .await
        .expect("policy");
    drop(conn);
    s.inactive("the organization refused the app").await;
}

#[tokio::test]
async fn the_token_is_past_its_own_time() {
    let s = SignIn::carbon().await;
    let jwt = &s.ctx.state.keys.jwt;
    assert_eq!(
        s.signed(jwt, &s.claims()).await["active"],
        true,
        "the claims below differ from an active token in one thing"
    );
    for ttl_seconds in [0, -5, -600] {
        let answer = s
            .signed(
                jwt,
                &AccessTokenInput {
                    ttl_seconds,
                    ..s.claims()
                },
            )
            .await;
        assert_eq!(answer, json!({"active": false}), "ttl {ttl_seconds}");
    }
    // Not valid yet (`nbf` in the future).
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let (_, mut claims) = jwt.sign_access(&s.claims()).expect("sign");
    claims.nbf = now + 600;
    let answer = s.check(&jwt.sign(&claims).expect("sign")).await;
    assert_eq!(answer, json!({"active": false}), "nbf");
}

#[tokio::test]
async fn the_token_belongs_to_another_app() {
    let s = SignIn::carbon().await;
    let (other, other_secret) = s.ctx.app("dm").await;
    s.ctx
        .membership(&other.app_id, &s.account.uuid, &[Scope::Profile])
        .await;
    for token in [&s.access, &s.refresh] {
        assert_eq!(
            s.ask(&other.app_id, &other_secret, token).await,
            json!({"active": false})
        );
    }
    // First-party tokens are never active for an app.
    let first_party = s.ctx.first_party_tokens(&s.account).await;
    for token in [&first_party.access_token, &first_party.refresh_token] {
        assert_eq!(s.check(token).await, json!({"active": false}));
    }
}

#[tokio::test]
async fn the_claims_do_not_match_the_sign_in() {
    let s = SignIn::carbon().await;
    let jwt = &s.ctx.state.keys.jwt;
    let inactive = json!({"active": false});
    let stranger = s.ctx.carbon().await;
    s.ctx
        .membership(&s.app_id, &stranger.uuid, &[Scope::Profile])
        .await;
    let answer = s
        .signed(
            jwt,
            &AccessTokenInput {
                account_uuid: &stranger.uuid,
                ..s.claims()
            },
        )
        .await;
    assert_eq!(answer, inactive, "the sign-in is another account's");
    let (other, _) = s.ctx.app("dm").await;
    let elsewhere = s
        .ctx
        .tokens_for(&s.account, &other.app_id, &[Scope::Profile])
        .await;
    let elsewhere = jwt
        .verify_access(&elsewhere.access_token, None)
        .expect("claims")
        .family_id()
        .expect("family");
    let answer = s
        .signed(
            jwt,
            &AccessTokenInput {
                family_id: elsewhere,
                ..s.claims()
            },
        )
        .await;
    assert_eq!(answer, inactive, "the sign-in is at another app");
    let answer = s
        .signed(
            jwt,
            &AccessTokenInput {
                family_id: Uuid::now_v7(),
                ..s.claims()
            },
        )
        .await;
    assert_eq!(answer, inactive, "no such sign-in");
    let (_, mut claims) = jwt.sign_access(&s.claims()).expect("sign");
    claims.fid = "not-a-uuid".into();
    let answer = s.check(&jwt.sign(&claims).expect("sign")).await;
    assert_eq!(answer, inactive, "the sign-in's id is not one");

    // Signed by someone else: another key, another key id, another issuer.
    let issuer = jwt.issuer();
    for (kid, issuer) in [
        (jwt.kid(), issuer),
        ("another-key", issuer),
        (jwt.kid(), "https://issuer.example"),
    ] {
        let (foreign, _) = JwtKeys::generate(kid, issuer).expect("key");
        let answer = s.signed(&foreign, &s.claims()).await;
        assert_eq!(answer, inactive, "{kid} {issuer}");
    }
}

#[tokio::test]
async fn the_refresh_token_was_used_or_its_family_ended() {
    let s = SignIn::carbon().await;
    let next = assert_tokens(&refresh(&s.ctx, &s.app_id, &s.secret, &s.refresh).await).clone();
    assert_eq!(s.check(&s.refresh).await, json!({"active": false}), "used");
    assert_eq!(s.check(&s.access).await["active"], true, "same sign-in");
    let next = crate::common::s(&next, "refresh_token").to_owned();
    assert_eq!(s.check(&next).await["active"], true);
    // Using it twice ends the family, and with it everything the sign-in gave out.
    refresh(&s.ctx, &s.app_id, &s.secret, &s.refresh).await;
    for token in [&next, &s.refresh, &s.access] {
        assert_eq!(s.check(token).await, json!({"active": false}), "ended");
    }
}

/// A first-party app has no memberships and no organization rule to pass; the sign-in and the
/// account still decide.
#[tokio::test]
async fn a_first_party_app_needs_no_membership() {
    let ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    let secret = accounts_core::crypto::random_token(accounts_core::crypto::prefix::APP_SECRET);
    sqlx::query("update apps set secret_hash = $2 where app_id = $1")
        .bind(FIRST_PARTY_APP_ID)
        .bind(ctx.state.keys.pepper.hash(&secret))
        .execute(&ctx.state.db)
        .await
        .expect("secret");
    ctx.exec("delete from memberships").await;
    let tokens = ctx.first_party_tokens(&carbon).await;
    let family = ctx
        .state
        .keys
        .jwt
        .verify_access(&tokens.access_token, None)
        .expect("claims")
        .family_id()
        .expect("family");
    let s = SignIn {
        account: carbon,
        app_id: FIRST_PARTY_APP_ID.into(),
        secret,
        access: tokens.access_token,
        refresh: tokens.refresh_token,
        family,
        ctx,
    };
    s.active("first-party").await;
    s.only_while(
        "revoked",
        "update token_families set revoked_at = now(), revoke_reason = 'signed_out'",
        "update token_families set revoked_at = null, revoke_reason = null",
    )
    .await;
    s.only_while(
        "unclaimed",
        "update accounts set status = 'unclaimed'",
        "update accounts set status = 'active'",
    )
    .await;
}

/// The check itself, without the app's sign-in: what a token costs more than one that is
/// refused before the database is asked.
#[tokio::test]
async fn an_access_token_is_checked_with_one_query() {
    let s = SignIn::carbon().await;
    let (signing_in, _) = queries_of(s.check("garbage")).await;
    let (all, answer) = queries_of(s.check(&s.access)).await;
    assert_eq!(answer["active"], true);
    assert_eq!(all.len() - signing_in.len(), 1, "{all:?}");
}
