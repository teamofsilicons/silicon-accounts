//! `silicon-accounts login`, `silicon-accounts login status`, `silicon-accounts logout`.

use serde_json::{Value, json};
use silicon_accounts_client::{
    AccountKind, AccountsClient, Contact, DevicePoll, TokenResponse, WaitEvent,
};
use time::OffsetDateTime;

use crate::cli::{LoginArgs, LoginCommand, LoginStatusArgs};
use crate::ctx::{Ctx, StoredChallenge, StoredSession};
use crate::error::{CliError, CliResult, EXIT_INTERRUPTED};
use crate::home;
use crate::output::{Outcome, json_time, kv, when};
use crate::util;

/// The status JSON shared by `login`, `login status`.
fn status_json(session: &StoredSession, verified: bool) -> Value {
    json!({
        "authenticated": true,
        "kind": session.kind.as_str(),
        "id": session.account.id,
        "uuid": session.account.uuid,
        "display_name": session.account.display_name,
        "expires_at": json_time(Some(session.expires_at)),
        "refresh_expires_at": json_time(session.refresh_expires_at),
        "url": session.url,
        "verified": verified,
    })
}

fn signed_in_text(session: &StoredSession) -> String {
    let name = if session.account.display_name.is_empty() {
        String::new()
    } else {
        format!(" ({})", session.account.display_name)
    };
    let mut text = format!(
        "Signed in as {}{name}, a {}.\n",
        session.who(),
        session.kind.title()
    );
    text.push_str(&kv(&[
        ("uuid", session.account.uuid.clone()),
        ("url", session.url.clone()),
        (
            "access token",
            format!(
                "{} (refreshed automatically)",
                when(Some(session.expires_at))
            ),
        ),
        ("session ends", when(session.refresh_expires_at)),
    ]));
    text
}

fn next_after_login(outcome: Outcome, kind: AccountKind) -> Outcome {
    match kind {
        AccountKind::Silicon => outcome
            .next(
                "silicon-accounts login --app <app_id>",
                "get a short-lived token to sign into an app",
            )
            .next("silicon-accounts whoami", "see your account and custodian"),
        AccountKind::Carbon => outcome
            .next("silicon-accounts whoami", "see your account")
            .next(
                "silicon-accounts silicon create --id si:<name>",
                "create a Silicon you are custodian of",
            )
            .next(
                "silicon-accounts custodian requests",
                "requests from Silicons that named you",
            ),
    }
}

pub async fn login(ctx: &Ctx, args: LoginArgs) -> CliResult<Outcome> {
    if let Some(LoginCommand::Status(status_args)) = &args.command {
        return status(ctx, status_args).await;
    }
    if let (Some(account), Some(app)) = (&args.account, &args.app) {
        let uuid = crate::cmd::account::linked_uuid(ctx, account).await?;
        let slt = crate::with_session!(ctx, |s| s.short_lived_token_for(app, &uuid))?;
        return Ok(Outcome::new(
            json!({"slt":slt.slt.expose(),"app_id":slt.app_id,"account_uuid":uuid,"expires_at":json_time(Some(slt.expires_at))}),
            slt.slt.expose().to_owned(),
        ));
    }
    let label = util::client_label(args.label.as_deref());
    let code_mode = args.email.is_some() || args.phone.is_some() || args.challenge.is_some();
    let silicon = args.silicon.clone().or_else(|| {
        if code_mode {
            None
        } else {
            std::env::var("ACCOUNTS_SILICON")
                .ok()
                .filter(|v| !v.trim().is_empty())
        }
    });
    let federated = args.federated.is_some() || args.github_actions;
    if federated && silicon.is_none() {
        return Err(CliError::invalid(
            "--federated signs a Silicon in with an outside token, but no si:id was given.",
            "Add --silicon si:<id> (or set ACCOUNTS_SILICON): the Silicon whose trust matches this CI job.",
        ));
    }
    if args.key.is_some() && silicon.is_none() {
        return Err(CliError::invalid(
            "--key signs a Silicon in, but no si:id was given.",
            "Add --silicon si:<id> (or set ACCOUNTS_SILICON).",
        ));
    }
    if (args.stk.is_some() || args.stk_stdin) && silicon.is_none() {
        return Err(CliError::invalid(
            "--stk and --stk-stdin sign in a Silicon, but no si:id was given.",
            "Add --silicon si:<id> (or set ACCOUNTS_SILICON).",
        ));
    }
    if args.code.is_some() && !code_mode {
        return Err(CliError::invalid(
            "--code finishes a code sign-in, but no --email, --phone or --challenge was given.",
            "Run `silicon-accounts login --email you@example.com` to send a code, then `silicon-accounts login --email you@example.com --code <code>`.",
        ));
    }
    if args.no_browser && (silicon.is_some() || code_mode) {
        ctx.out.notice(
            "Note: --no-browser only matters for the browser (device) sign-in; ignoring it.",
        );
    }

    // Already signed in as the requested account: reuse the session, but only once the service
    // confirmed it is still alive. A session revoked elsewhere (`silicon-accounts sessions revoke`, an STK
    // rotation, a sign-out on another machine) is not "signed in": it falls through to a real
    // sign-in with the credentials given (or the browser or code flow).
    let explicit = silicon.is_some() || code_mode;
    if !args.force
        && let Some(current) = ctx.current_session()?
    {
        let same = match &silicon {
            Some(id) => util::with_prefix(id, AccountKind::Silicon) == current.account.id,
            None => !explicit,
        };
        if same {
            match reuse_session(ctx, args.app.as_deref()).await {
                Ok(outcome) => return Ok(outcome),
                Err(err) if err.code == "session_ended" => {
                    ctx.out
                        .notice(&format!("{} Signing in again.", err.message));
                }
                Err(err) => return Err(err),
            }
        }
    }

    let previous = ctx.load_session()?;
    let key_file = args.key.clone().or_else(|| {
        if args.stk.is_some() || args.stk_stdin {
            None
        } else {
            std::env::var("ACCOUNTS_SILICON_KEY")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .map(std::path::PathBuf::from)
        }
    });
    let mut federation = None;
    let (tokens, method) = if let (true, Some(id)) = (federated, &silicon) {
        let (tokens, stored) = federated_login(ctx, &args, id).await?;
        federation = stored;
        (tokens, "federated")
    } else if let (Some(id), Some(file)) = (&silicon, &key_file) {
        (key_login(ctx, id, file, &label).await?, "silicon_key")
    } else if let Some(id) = silicon {
        (silicon_login(ctx, &args, &id, &label).await?, "silicon_stk")
    } else if code_mode {
        match code_login(ctx, &args, &label).await? {
            CodeLogin::Tokens(tokens, method) => (*tokens, method),
            CodeLogin::Pending(outcome) => return Ok(outcome),
        }
    } else {
        (device_login(ctx, &args, &label).await?, "device")
    };

    let me = if tokens.account.is_none() {
        Some(
            ctx.client()?
                .with_token(tokens.access_token.expose())
                .me()
                .await?,
        )
    } else {
        None
    };
    let mut session = ctx.store_tokens(&tokens, me.as_ref(), method)?;
    if federation.is_some() {
        session.federation = federation;
        ctx.save_session(&session)?;
    }
    let _ = home::remove_file(&ctx.home()?.file("login-challenge.json"));

    if let Some(previous) = previous
        && previous.refresh_token != session.refresh_token
    {
        retire_previous(ctx, &previous, &session).await;
    }

    if let Some(app_id) = &args.app {
        return short_lived_token(ctx, &session, app_id).await;
    }
    let outcome = Outcome::new(status_json(&session, true), signed_in_text(&session));
    Ok(next_after_login(outcome, session.kind))
}

/// The stored session, checked with the service: with `app`, the short-lived token minted with it
/// (that call is the check); otherwise `GET /v1/me`. Both refresh an expired access token once.
/// Fails with `session_ended` when the session was revoked or its refresh was refused (the stored
/// session is then deleted), so the caller signs in again instead of reporting a dead session.
async fn reuse_session(ctx: &Ctx, app: Option<&str>) -> CliResult<Outcome> {
    if let Some(app_id) = app {
        let session = ctx.session().await?;
        return short_lived_token(ctx, &session, app_id).await;
    }
    let me = match crate::with_session!(ctx, |s| s.me()) {
        Ok(me) => me,
        // A 401 the refresh did not get past (e.g. a refresh that raced another process) is
        // still a session that does not work.
        Err(err) if err.status == Some(401) => {
            let stored = ctx.load_session()?;
            return Err(CliError::new(
                crate::error::EXIT_AUTH,
                "session_ended",
                format!(
                    "Your session as {} was refused: {}",
                    stored.as_ref().map_or("this account", StoredSession::who),
                    err.message
                ),
                "Sign in again with `silicon-accounts login`.",
            ));
        }
        Err(err) => return Err(err),
    };
    let mut session = ctx.session().await?;
    if session.account.id != me.id || session.account.display_name != me.display_name {
        session.account.id.clone_from(&me.id);
        session.account.display_name.clone_from(&me.display_name);
        ctx.save_session(&session)?;
    }
    let text = format!(
        "Already signed in as {} ({}); the session is active. Use `silicon-accounts login --force` to sign in again, or `silicon-accounts logout` first.",
        session.who(),
        session.kind.title()
    );
    let mut json = status_json(&session, true);
    json["reused"] = json!(true);
    Ok(next_after_login(Outcome::new(json, text), session.kind))
}

/// Best-effort revocation of the session being replaced.
pub(crate) async fn retire_previous(ctx: &Ctx, previous: &StoredSession, current: &StoredSession) {
    let Some(refresh) = previous.refresh_token.as_deref() else {
        return;
    };
    if previous.url != current.url {
        ctx.out.notice(&format!(
            "Replaced your session at {} ({}); it stays valid there until it is revoked from `silicon-accounts sessions list`.",
            previous.url,
            previous.who()
        ));
        return;
    }
    if let Ok(client) = ctx.client() {
        if client.revoke_first_party(refresh).await.is_err() {
            ctx.out.warn(&format!(
                "Could not revoke your previous session as {}; revoke it with `silicon-accounts sessions list` / `silicon-accounts sessions revoke`.",
                previous.who()
            ));
        } else if previous.account.uuid != current.account.uuid {
            ctx.out.notice(&format!(
                "Signed out of {} first: this home holds one session at a time (use separate homes, e.g. SILICON_HOME, to stay signed in as several accounts).",
                previous.who()
            ));
        }
    }
}

async fn silicon_login(
    ctx: &Ctx,
    args: &LoginArgs,
    id: &str,
    label: &str,
) -> CliResult<TokenResponse> {
    let id = util::with_prefix(id, AccountKind::Silicon);
    if !id.starts_with("si:") {
        return Err(CliError::invalid(
            format!("`{id}` is not a Silicon id: Silicon ids start with si: (e.g. si:scout)."),
            "Carbons sign in with `silicon-accounts login` (browser) or `--email` / `--phone`.",
        ));
    }
    let stk = if let Some(stk) = &args.stk {
        ctx.out.warn("Passing an STK as an argument exposes it to other processes and your shell history; prefer --stk-stdin or ACCOUNTS_STK.");
        stk.clone()
    } else if args.stk_stdin {
        util::read_secret_stdin("the STK")?
    } else if let Some(stk) = std::env::var("ACCOUNTS_STK")
        .ok()
        .filter(|v| !v.trim().is_empty())
    {
        stk
    } else if util::interactive(ctx.global.json) {
        util::prompt_secret(&format!("STK for {id}: "))?
    } else {
        return Err(CliError::invalid(
            format!("No STK was given for {id}."),
            "Pipe it with --stk-stdin, set ACCOUNTS_STK, or pass --stk.",
        ));
    };
    let stk = util::normalize_stk(&stk)?;
    let client = ctx.client()?;
    Ok(client.silicon_login(&id, &stk, Some(label)).await?)
}

async fn key_login(
    ctx: &Ctx,
    id: &str,
    file: &std::path::Path,
    label: &str,
) -> CliResult<TokenResponse> {
    let id = util::with_prefix(id, AccountKind::Silicon);
    if !id.starts_with("si:") {
        return Err(CliError::invalid(
            format!("`{id}` is not a Silicon id: Silicon ids start with si: (e.g. si:scout)."),
            "Only Silicons sign in with a key.",
        ));
    }
    let key = silicon_accounts_client::SiliconSigningKey::from_file(file)?;
    let client = ctx.client()?;
    Ok(client
        .silicon_login_with_key(&id, &key, None, Some(label))
        .await?)
}

/// Signs a Silicon in with an outside OIDC token it is trusted for: the token from
/// `--federated <TOKEN|@FILE|env:VAR>`, or from GitHub Actions with `--github-actions`. Returns
/// the tokens and, when the source can be read again, how to sign in again on expiry.
async fn federated_login(
    ctx: &Ctx,
    args: &LoginArgs,
    id: &str,
) -> CliResult<(TokenResponse, Option<crate::ctx::StoredFederation>)> {
    use silicon_accounts_client::TokenSource;
    let id = util::with_prefix(id, AccountKind::Silicon);
    let client = ctx.client()?;
    let source = if args.github_actions {
        let audience = match &args.audience {
            Some(a) if !a.trim().is_empty() => a.trim().to_owned(),
            // A trust's default audience is the service's public URL.
            _ => client
                .meta()
                .await?
                .public_url
                .trim_end_matches('/')
                .to_owned(),
        };
        TokenSource::GithubActions { audience }
    } else {
        match args.federated.as_deref().map(str::trim) {
            Some(spec) if !spec.is_empty() => TokenSource::parse(spec),
            _ => {
                return Err(CliError::invalid(
                    "--federated needs the outside token: the token itself, @<file> or env:<VARIABLE>.",
                    "In GitHub Actions use --federated --github-actions; in GitLab CI pass env:<the id_tokens variable>.",
                ));
            }
        }
    };
    // A re-exchange later may run from another directory.
    let source = match source {
        TokenSource::File(p) => TokenSource::File(std::path::absolute(&p).unwrap_or(p)),
        other => other,
    };
    if matches!(source, TokenSource::Literal(_)) {
        ctx.out.warn("Passing a token as an argument exposes it to other processes; prefer env:VAR or @file.");
    }
    let token = source.read().await?;
    let tokens = client.exchange_federated_token(&id, token.expose()).await?;
    let stored = source
        .is_rereadable()
        .then(|| crate::ctx::StoredFederation {
            silicon: id.clone(),
            source: source.describe(),
            audience: match &source {
                TokenSource::GithubActions { audience } => Some(audience.clone()),
                _ => None,
            },
        });
    Ok((tokens, stored))
}

enum CodeLogin {
    Tokens(Box<TokenResponse>, &'static str),
    Pending(Outcome),
}

async fn code_login(ctx: &Ctx, args: &LoginArgs, label: &str) -> CliResult<CodeLogin> {
    let client = ctx.client()?;
    let (url, _) = ctx.url()?;
    let challenge_path = ctx.home()?.file("login-challenge.json");
    let method = if args.phone.is_some() {
        "phone"
    } else {
        "email"
    };

    if let Some(challenge_id) = &args.challenge {
        let code = match &args.code {
            Some(code) => code.clone(),
            None if util::interactive(ctx.global.json) => util::prompt("6-digit code: ")?,
            None => {
                return Err(CliError::invalid(
                    "--challenge needs the code too.",
                    format!(
                        "Run `silicon-accounts login --challenge {challenge_id} --code <6-digit code>`."
                    ),
                ));
            }
        };
        let tokens = client
            .cli_login_verify(challenge_id, &code, Some(label))
            .await?;
        return Ok(CodeLogin::Tokens(Box::new(tokens), method));
    }

    let contact = match (&args.email, &args.phone) {
        (Some(email), _) => Contact::Email(email.trim().to_owned()),
        (None, Some(phone)) => Contact::Phone {
            phone: phone.trim().to_owned(),
            country: args.country.clone(),
        },
        (None, None) => {
            return Err(CliError::invalid(
                "A code sign-in needs --email, --phone or --challenge.",
                "Run `silicon-accounts login --email you@example.com`.",
            ));
        }
    };
    let key = contact.value().trim().to_ascii_lowercase();
    let flag = if matches!(contact, Contact::Email(_)) {
        "--email"
    } else {
        "--phone"
    };

    if let Some(code) = &args.code {
        let saved: Option<StoredChallenge> = home::read_json(&challenge_path)?;
        let Some(saved) = saved.filter(|s| s.contact == key && s.url == url) else {
            return Err(CliError::invalid(
                format!(
                    "No sign-in code is waiting for {}: --code finishes a sign-in that `silicon-accounts login {flag} {}` started.",
                    contact.value(),
                    contact.value()
                ),
                format!(
                    "Run `silicon-accounts login {flag} {}` first to send a code, then rerun with --code.",
                    contact.value()
                ),
            ));
        };
        let tokens = client
            .cli_login_verify(&saved.challenge_id, code, Some(label))
            .await?;
        return Ok(CodeLogin::Tokens(Box::new(tokens), method));
    }

    let challenge = client.cli_login_start(&contact).await?;
    let stored = StoredChallenge {
        challenge_id: challenge.challenge_id.clone(),
        contact: key,
        destination: challenge.destination.clone(),
        expires_at: challenge.expires_at,
        url,
    };
    home::write_json(&challenge_path, &stored)?;

    if util::interactive(ctx.global.json) {
        ctx.out.essential(
            &format!(
                "A 6-digit code was sent to {} (valid {}).",
                challenge.destination,
                until(challenge.expires_at)
            ),
            &json!({}),
        );
        for attempt in 1..=3 {
            let code = util::prompt("Code: ")?;
            match client
                .cli_login_verify(&challenge.challenge_id, &code, Some(label))
                .await
            {
                Ok(tokens) => return Ok(CodeLogin::Tokens(Box::new(tokens), method)),
                Err(err)
                    if (err.is_code("invalid_code") || err.is_code("invalid_input"))
                        && attempt < 3 =>
                {
                    ctx.out.warn(&err.message());
                }
                Err(err) => return Err(err.into()),
            }
        }
    }

    let finish = format!(
        "silicon-accounts login {flag} {} --code <code>",
        contact.value()
    );
    let text = format!(
        "A 6-digit code was sent to {} (valid {}).\nFinish signing in with:\n  {finish}",
        challenge.destination,
        until(challenge.expires_at)
    );
    let json = json!({
        "status": "code_sent",
        "authenticated": false,
        "challenge_id": challenge.challenge_id,
        "destination": challenge.destination,
        "expires_at": json_time(challenge.expires_at),
        "next": finish,
    });
    Ok(CodeLogin::Pending(Outcome::new(json, text)))
}

fn until(t: Option<OffsetDateTime>) -> String {
    match t {
        Some(t) => format!("until {}", when(Some(t))),
        None => "for 10 minutes".to_owned(),
    }
}

async fn device_login(ctx: &Ctx, args: &LoginArgs, label: &str) -> CliResult<TokenResponse> {
    let client: &AccountsClient = ctx.client()?;
    let device = client
        .device_authorize_with_info(
            None,
            None,
            Some(label),
            Some(std::env::consts::OS),
            util::local_timezone().as_deref(),
        )
        .await?;
    let expires_at = OffsetDateTime::now_utc()
        + time::Duration::seconds(i64::try_from(device.expires_in).unwrap_or(600));
    let opened = !args.no_browser && util::open_browser(device.browser_url());
    let browser_note = if opened {
        "Your browser was opened; confirm the code there.".to_owned()
    } else {
        format!(
            "Open {} in a browser where you are signed in (or sign in there first).",
            device.browser_url()
        )
    };
    ctx.out.essential(
        &format!(
            "To sign in, go to {} and enter the code\n\n    {}\n\n{browser_note}\nWaiting for approval (the code expires in {} minutes; Ctrl-C to cancel)…",
            device.verification_uri,
            device.user_code,
            device.expires_in.div_ceil(60)
        ),
        &json!({
            "event": "device_code",
            "user_code": device.user_code,
            "verification_uri": device.verification_uri,
            "verification_uri_complete": device.verification_uri_complete,
            "expires_at": json_time(Some(expires_at)),
            "browser_opened": opened,
        }),
    );
    let out = ctx.out;
    let wait = client.wait_for_device_tokens(&device, |event| match event {
        WaitEvent::Polled(DevicePoll::SlowDown) => out.progress(
            "The service asked to poll more slowly; waiting a bit longer between checks.",
        ),
        WaitEvent::TransientError { error, retry_in } => {
            out.warn(&format!(
                "{} Retrying in {}s.",
                error.message(),
                retry_in.as_secs()
            ));
        }
        _ => {}
    });
    let tokens = tokio::select! {
        result = wait => result?,
        _ = tokio::signal::ctrl_c() => {
            return Err(CliError::new(
                EXIT_INTERRUPTED,
                "interrupted",
                format!("Stopped waiting for approval of code {}.", device.user_code),
                "Run `silicon-accounts login` again to get a new code.",
            ));
        }
    };
    Ok(tokens)
}

/// Mints a short-lived token for an app with the stored session.
pub async fn short_lived_token(
    ctx: &Ctx,
    session: &StoredSession,
    app_id: &str,
) -> CliResult<Outcome> {
    let app_id = app_id.trim().to_owned();
    let slt = crate::with_session!(ctx, |s| s.short_lived_token(&app_id))?;
    ctx.out.notice(&format!(
        "Short-lived token for {} as {}: single use, valid {}. The app exchanges it with grant_type=urn:silicon:params:oauth:grant-type:slt.",
        slt.app_id,
        session.who(),
        until(Some(slt.expires_at))
    ));
    let json = json!({ "slt": slt.slt.expose(), "app_id": slt.app_id, "expires_at": json_time(Some(slt.expires_at)) });
    Ok(Outcome::new(json, slt.slt.expose().to_owned()))
}

async fn status(ctx: &Ctx, args: &LoginStatusArgs) -> CliResult<Outcome> {
    let (url, _) = ctx.url()?;
    let not_signed_in = |json: Value, text: String| {
        Outcome::new(json, text)
            .next(
                "silicon-accounts login",
                "sign in as a Carbon (browser code)",
            )
            .next(
                "silicon-accounts login --silicon si:<id> --stk-stdin",
                "sign in as a Silicon",
            )
            .exit(if ctx.out.json { 0 } else { 1 })
    };
    let Some(stored) = ctx.load_session()? else {
        return Ok(not_signed_in(
            json!({ "authenticated": false }),
            format!("Not signed in to {url}."),
        ));
    };
    if stored.url.trim_end_matches('/') != url {
        return Ok(not_signed_in(
            json!({ "authenticated": false, "reason": "signed_in_elsewhere", "session_url": stored.url }),
            format!(
                "Not signed in to {url} (you are signed in to {} as {}).",
                stored.url,
                stored.who()
            ),
        ));
    }
    if args.offline {
        let ended = stored
            .refresh_expires_at
            .is_some_and(|t| t <= OffsetDateTime::now_utc());
        if ended {
            return Ok(not_signed_in(
                json!({ "authenticated": false, "reason": "session_ended" }),
                format!("Your session as {} has ended.", stored.who()),
            ));
        }
        return Ok(Outcome::new(
            status_json(&stored, false),
            signed_in_text(&stored),
        ));
    }
    match crate::with_session!(ctx, |s| s.me()) {
        Ok(me) => {
            let mut session = ctx.session().await?;
            if session.account.id != me.id || session.account.display_name != me.display_name {
                session.account.id.clone_from(&me.id);
                session.account.display_name.clone_from(&me.display_name);
                ctx.save_session(&session)?;
            }
            Ok(Outcome::new(
                status_json(&session, true),
                signed_in_text(&session),
            ))
        }
        Err(err) if err.code == "session_ended" => Ok(not_signed_in(
            json!({ "authenticated": false, "reason": "session_ended", "message": err.message }),
            format!(
                "{} Sign in again with `silicon-accounts login`.",
                err.message
            ),
        )),
        Err(err) if err.transport => {
            ctx.out.warn(&format!(
                "{} Reporting the stored session without checking it.",
                err.message
            ));
            let mut json = status_json(&stored, false);
            json["warning"] = json!(err.message);
            Ok(Outcome::new(json, signed_in_text(&stored)))
        }
        Err(err) => Err(err),
    }
}

pub async fn logout(ctx: &Ctx) -> CliResult<Outcome> {
    let Some(stored) = ctx.load_session()? else {
        return Ok(Outcome::new(
            json!({ "signed_out": false, "reason": "not_signed_in" }),
            "You were not signed in; nothing to do.",
        ));
    };
    let mut revoked = false;
    if let Some(refresh) = stored.refresh_token.as_deref() {
        let client = AccountsClient::builder()
            .base_url(&stored.url)
            .user_agent(format!(
                "silicon-accounts-cli/{}",
                env!("CARGO_PKG_VERSION")
            ))
            .allow_insecure_http(true)
            .build();
        match client {
            Ok(client) => match client.revoke_first_party(refresh).await {
                Ok(()) => revoked = true,
                Err(err) => ctx.out.warn(&format!(
                    "Could not revoke the session at {}: {} The local session is deleted anyway; revoke it later from `silicon-accounts sessions list` on another device.",
                    stored.url,
                    err.message()
                )),
            },
            Err(err) => ctx.out.warn(&err.message()),
        }
    }
    ctx.clear_session()?;
    let text = format!("Signed out of {} ({}).", stored.who(), stored.url);
    Ok(Outcome::new(
        json!({ "signed_out": true, "id": stored.account.id, "uuid": stored.account.uuid, "revoked": revoked }),
        text,
    )
    .next("silicon-accounts login", "sign in again"))
}
