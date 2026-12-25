//! Regressions the end-to-end suites found: `login` reusing a session that was revoked
//! elsewhere, a Silicon's webhook deliveries, a reader that closed stdout, argument errors in
//! JSON, report diagnostics, import exit codes and dry runs, and sign-in setup changes that change
//! nothing.

#![allow(clippy::unwrap_used)]

mod support;

use std::process::{Output, Stdio};

use predicates::prelude::*;
use serde_json::{Value, json};
use support::{APP_ID, APP_SECRET, CARBON_EMAIL, Env, Mock, STK, stdout_json};

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn silicon_login(env: &Env, mock: &Mock, stk: &str, extra: &[&str]) -> Output {
    let mut args = vec![
        "--url",
        mock.url.as_str(),
        "login",
        "--silicon",
        "si:scout",
        "--stk-stdin",
        "--json",
    ];
    args.extend_from_slice(extra);
    env.cmd()
        .args(&args)
        .write_stdin(format!("{stk}\n"))
        .output()
        .unwrap()
}

fn carbon_login(env: &Env, mock: &Mock) {
    let base = ["--url", mock.url.as_str(), "login", "--email", CARBON_EMAIL];
    env.cmd().args(base).arg("--json").assert().success();
    env.cmd()
        .args(base)
        .args(["--code", "123456", "--json"])
        .assert()
        .success();
}

#[test]
fn login_checks_a_stored_session_before_reusing_it() {
    let mock = Mock::start();
    let (fresh, with_app, stale) = (Env::new(), Env::new(), Env::new());
    for env in [&fresh, &with_app, &stale] {
        let output = silicon_login(env, &mock, STK, &[]);
        assert!(output.status.success(), "{}", stderr(&output));
    }

    // Alive: reused after the service confirmed it (verified), no second sign-in.
    let logins = mock.count("POST", "/v1/silicons/login");
    let again = silicon_login(&fresh, &mock, STK, &[]);
    assert!(again.status.success(), "{}", stderr(&again));
    let json = stdout_json(&again);
    assert_eq!(json["authenticated"], true);
    assert_eq!(json["verified"], true);
    assert_eq!(json["reused"], true);
    assert_eq!(mock.count("POST", "/v1/silicons/login"), logins);

    // The custodian rotates the STK: every session from before is revoked.
    let rotated = "stk-00112233aabb";
    mock.rotate_stk(rotated);

    // The new STK, where a session from before the rotation is stored: a real sign-in.
    let output = silicon_login(&fresh, &mock, rotated, &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    let json = stdout_json(&output);
    assert_eq!(json["authenticated"], true);
    assert_eq!(json["verified"], true);
    assert!(json.get("reused").is_none(), "{json}");
    assert_eq!(mock.count("POST", "/v1/silicons/login"), logins + 1);
    assert!(stderr(&output).is_empty() || !stderr(&output).contains("Already signed in"));
    let status = stdout_json(
        &fresh
            .cmd()
            .args(["login", "status", "--json"])
            .output()
            .unwrap(),
    );
    assert_eq!(status["authenticated"], true);
    assert_eq!(status["verified"], true);

    // …with --app: signs in and prints the token, not session_ended.
    let output = silicon_login(&with_app, &mock, rotated, &["--app", "remind"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout_json(&output)["slt"], "slt_test_token");

    // The old STK: refused, never "authenticated" on the strength of the dead stored session.
    let output = silicon_login(&stale, &mock, STK, &[]);
    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
    assert_eq!(stdout_json(&output)["error"]["code"], "invalid_credentials");
}

#[test]
fn login_where_the_session_was_revoked_elsewhere_starts_a_new_sign_in() {
    let mock = Mock::start();
    let env = Env::new();
    carbon_login(&env, &mock);

    // Still alive: `silicon-accounts login` says so without a new sign-in.
    let output = env
        .cmd()
        .args(["login", "--no-browser", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout_json(&output)["reused"], true);
    assert_eq!(mock.count("POST", "/v1/device/authorize"), 0);

    // Revoked from another terminal: a device code is shown and the new sign-in completes.
    mock.revoke_carbon_session();
    let output = env
        .cmd()
        .args(["login", "--no-browser", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("\"event\":\"device_code\""),
        "{}",
        stderr(&output)
    );
    let json = stdout_json(&output);
    assert_eq!(json["authenticated"], true);
    assert_eq!(json["verified"], true);
    assert_eq!(mock.count("POST", "/v1/device/authorize"), 1);
    let status = env
        .cmd()
        .args(["login", "status", "--json"])
        .output()
        .unwrap();
    assert_eq!(status.status.code(), Some(0), "{}", stderr(&status));
}

#[test]
fn a_silicon_and_its_custodian_see_and_replay_its_webhook_deliveries() {
    let mock = Mock::start();
    let silicon = Env::new();
    assert!(silicon_login(&silicon, &mock, STK, &[]).status.success());

    // The tree has the commands.
    silicon
        .cmd()
        .args(["webhook", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("deliveries"))
        .stdout(predicate::str::contains("delivery"))
        .stdout(predicate::str::contains("replay"));

    let output = silicon
        .cmd()
        .args(["webhook", "deliveries", "--status", "failed", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let page = stdout_json(&output);
    assert_eq!(page["items"][0]["id"], "d-1");
    assert_eq!(page["items"][0]["status"], "failed");
    // Timestamps and nulls come out as the API wrote them.
    assert_eq!(page["items"][0]["created_at"], "2026-10-03T12:00:00.000Z");
    assert_eq!(page["items"][0]["next_attempt_at"], Value::Null);
    assert_eq!(
        mock.queries("GET", "/v1/me/webhook/deliveries"),
        vec!["status=failed".to_owned()]
    );
    silicon
        .cmd()
        .args(["webhook", "deliveries"])
        .assert()
        .success()
        .stdout(predicate::str::contains("d-1"))
        .stdout(predicate::str::contains("silicon.updated"));

    silicon
        .cmd()
        .args(["webhook", "delivery", "d-1"])
        .assert()
        .success()
        .stdout(predicate::str::contains("HTTP 503"))
        .stdout(predicate::str::contains("\"type\": \"silicon.updated\""));

    // Replay every failed one: what is left and what is never replayed is said.
    let output = silicon
        .cmd()
        .args(["webhook", "replay", "--failed", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let result = stdout_json(&output);
    assert_eq!(result["replayed"], json!(["d-1"]));
    assert_eq!(result["remaining"], 3);
    let sent: Value =
        serde_json::from_str(&mock.requests("POST", "/v1/me/webhook/replay")[0].1).unwrap();
    assert_eq!(sent, json!({ "status": "failed" }));
    silicon
        .cmd()
        .args(["webhook", "replay", "d-1", "d-pending"])
        .assert()
        .success()
        .stdout(predicate::str::contains("re-queued 1 deliveries"))
        .stdout(predicate::str::contains("1 already_pending"))
        .stdout(predicate::str::contains("test pings are never replayed"));
    // No ids and no --failed: a precise usage error naming what is missing.
    let output = silicon
        .cmd()
        .args(["webhook", "replay", "--json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let message = stdout_json(&output)["error"]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(message.contains("<IDS>"), "{message}");

    // The custodian, for the Silicon.
    let custodian = Env::new();
    carbon_login(&custodian, &mock);
    let output = custodian
        .cmd()
        .args(["silicon", "webhook", "deliveries", "si:scout", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let page = stdout_json(&output);
    assert_eq!(page["items"][0]["id"], "d-1");
    assert_eq!(page["next_cursor"], "c-2");
    custodian
        .cmd()
        .args(["silicon", "webhook", "delivery", "si:scout", "d-1"])
        .assert()
        .success()
        .stdout(predicate::str::contains("delivery"));
    let output = custodian
        .cmd()
        .args([
            "silicon",
            "webhook",
            "replay",
            "si:scout",
            "--failed",
            "--since",
            "2026-10-01T00:00:00Z",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let sent: Value =
        serde_json::from_str(&mock.requests("POST", "/v1/me/silicons/b9Z/webhook/replay")[0].1)
            .unwrap();
    assert_eq!(
        sent,
        json!({ "status": "failed", "since": "2026-10-01T00:00:00Z" })
    );
}

#[test]
fn a_reader_that_closed_stdout_never_makes_the_cli_panic() {
    let mock = Mock::start();
    let signed_in = Env::new();
    assert!(silicon_login(&signed_in, &mock, STK, &[]).status.success());
    let signed_out = Env::new();
    let cases: Vec<(&Env, Vec<&str>, i32)> = vec![
        (&signed_out, vec![], 0),
        (&signed_out, vec!["--json"], 0),
        (&signed_out, vec!["help", "--json"], 0),
        (&signed_out, vec!["docs", "silicons"], 0),
        (&signed_out, vec!["frobnicate", "--json"], 2),
        (&signed_out, vec!["whoami", "--json"], 3),
        (&signed_out, vec!["login", "status", "--json"], 0),
        (&signed_out, vec!["login", "status"], 1),
        (&signed_in, vec!["whoami"], 0),
        (&signed_in, vec!["login", "status", "--json"], 0),
        (&signed_in, vec!["login", "--app", "remind", "--json"], 0),
    ];
    for (env, args, code) in cases {
        // The reading end is closed before the CLI starts: its first write fails with EPIPE.
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = env
            .std_cmd()
            .args(&args)
            .stdout(writer)
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(code),
            "silicon-accounts {args:?}: {}",
            stderr(&output)
        );
        assert!(
            !stderr(&output).contains("panicked"),
            "silicon-accounts {args:?}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn json_argument_errors_name_the_missing_argument() {
    let env = Env::new();
    let output = env
        .cmd()
        .args(["silicon", "create", "--json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let error = stdout_json(&output)["error"].clone();
    assert_eq!(error["code"], "invalid_arguments");
    assert_eq!(
        error["message"],
        "the following required arguments were not provided: --id <SI_ID>"
    );
    assert_eq!(error["details"]["arguments"], json!(["--id <SI_ID>"]));
    assert!(
        error["hint"]
            .as_str()
            .unwrap()
            .contains("Usage: silicon-accounts silicon create --id <SI_ID>"),
        "{error}"
    );

    let output = env
        .cmd()
        .args([
            "app",
            "proof",
            "app-verification",
            "--app-id",
            APP_ID,
            "--app-secret-stdin",
            "--json",
        ])
        .write_stdin(format!("{APP_SECRET}\n"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let message = stdout_json(&output)["error"]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(message.contains("--to <APP_ID>"), "{message}");
}

#[test]
fn report_diagnostics_never_make_a_message_too_long() {
    let mock = Mock::start();
    let env = Env::new();
    let typed = format!("edge {}", "e".repeat(9985));
    assert_eq!(typed.chars().count(), 9990);
    let output = env
        .cmd()
        .args(["--url", &mock.url, "report", "-", "--json"])
        .write_stdin(typed.clone())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout_json(&output)["diagnostics_included"], false);
    let sent: Value = serde_json::from_str(&mock.requests("POST", "/v1/reports")[0].1).unwrap();
    assert_eq!(sent["message"], typed.as_str());

    // A short one carries them.
    let output = env
        .cmd()
        .args(["--url", &mock.url, "report", "login is slow", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout_json(&output)["diagnostics_included"], true);
    let sent: Value = serde_json::from_str(&mock.requests("POST", "/v1/reports")[1].1).unwrap();
    assert!(
        sent["message"]
            .as_str()
            .unwrap()
            .contains("\n\n--\nsilicon-accounts CLI "),
        "{sent}"
    );

    // Over the limit as typed: refused before sending, with the typed length.
    let output = env
        .cmd()
        .args(["--url", &mock.url, "report", "-", "--json"])
        .write_stdin(format!("{typed}{}", "o".repeat(11)))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let message = stdout_json(&output)["error"]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        message.contains("10000") && message.contains("10001"),
        "{message}"
    );
    assert_eq!(mock.count("POST", "/v1/reports"), 2);
}

#[test]
fn import_status_exits_1_for_a_failed_job_and_says_when_it_was_a_dry_run() {
    let mock = Mock::start();
    let env = Env::new();
    let app = [
        "--url",
        mock.url.as_str(),
        "app",
        "--app-id",
        APP_ID,
        "--app-secret",
        APP_SECRET,
    ];
    for wait in [true, false] {
        let mut args = app.to_vec();
        args.extend(["import", "status", "job-failed", "--json"]);
        if wait {
            args.push("--wait");
        }
        let output = env.cmd().args(&args).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
        assert_eq!(stdout_json(&output)["status"], "failed");
    }
    let mut args = app.to_vec();
    args.extend(["import", "status", "job-1", "--wait"]);
    env.cmd()
        .args(&args)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Import job-1: completed (3/3 rows).\n",
        ))
        .stdout(predicate::str::contains("created "));

    let mut args = app.to_vec();
    args.extend(["import", "status", "job-dry"]);
    env.cmd()
        .args(&args)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Import job-dry: completed (3/3 rows) as a dry run: nothing was written",
        ))
        .stdout(predicate::str::contains("would create"))
        .stderr(predicate::str::contains("without --dry-run"));
}

#[test]
fn silicon_app_owner_uses_session_without_secret_and_server_keeps_authority() {
    let mock = Mock::start();
    let env = Env::new();
    let base = [
        "--url",
        mock.url.as_str(),
        "--json",
        "app",
        "--app-id",
        APP_ID,
    ];
    let missing = env
        .cmd()
        .args(base)
        .args(["config", "get"])
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert_eq!(
        stdout_json(&missing)["error"]["code"],
        "app_credentials_required"
    );
    assert_eq!(mock.count("GET", "/v1/apps/briefcase"), 0);

    assert!(silicon_login(&env, &mock, STK, &[]).status.success());
    mock.state.lock().unwrap().app_owner_session = true;
    let before = env
        .cmd()
        .args(base)
        .args(["config", "get"])
        .output()
        .unwrap();
    assert!(before.status.success(), "{}", stderr(&before));
    let before = stdout_json(&before);
    assert_eq!(before["signin_config"]["public_client"], false);
    let result = env
        .cmd()
        .args(base)
        .args([
            "config",
            "set",
            "-",
            "--expected-version",
            "4",
            "--idempotency-key",
            "owner-config-test",
        ])
        .write_stdin(r#"{"public_client":true}"#)
        .output()
        .unwrap();
    assert!(result.status.success(), "{}", stderr(&result));
    let after = stdout_json(&result);
    assert_eq!(after["signin_config"]["public_client"], true);
    assert_eq!(
        after["signin_config"]["redirect_uris"],
        before["signin_config"]["redirect_uris"]
    );
    let requests = mock.requests("PATCH", "/v1/apps/briefcase/signin-config");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].0.as_deref(), Some("Bearer at-1"));
    assert_eq!(
        serde_json::from_str::<Value>(&requests[0].1).unwrap(),
        json!({"public_client":true,"expected_version":4})
    );

    // Removing server-side ownership denies the next mutation; local session kind
    // never grants app authority and no secret is silently substituted.
    mock.state.lock().unwrap().app_owner_session = false;
    let denied = env
        .cmd()
        .args(base)
        .args(["config", "set", "-", "--expected-version", "5"])
        .write_stdin(r#"{"public_client":false}"#)
        .output()
        .unwrap();
    assert!(!denied.status.success());
    assert_eq!(stdout_json(&denied)["error"]["code"], "not_app_owner");
    assert!(mock.state.lock().unwrap().public_client);
    assert_eq!(mock.count("PATCH", "/v1/apps/briefcase/signin-config"), 2);
}

#[test]
fn a_sign_in_setup_change_that_changes_nothing_says_so() {
    let mock = Mock::start();
    let env = Env::new();
    let app = [
        "--url",
        mock.url.as_str(),
        "app",
        "--app-id",
        APP_ID,
        "--app-secret",
        APP_SECRET,
    ];
    let same = r#"{"redirect_uris":["http://127.0.0.1:8593/briefcase/callback"]}"#;
    let mut args = app.to_vec();
    args.extend(["config", "set", "-"]);
    env.cmd()
        .args(&args)
        .write_stdin(same)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "No change: briefcase already has these settings (the sign-in setup is still version 4).",
        ));
    let mut json_args = args.clone();
    json_args.push("--json");
    let output = env
        .cmd()
        .args(&json_args)
        .write_stdin(same)
        .output()
        .unwrap();
    assert_eq!(stdout_json(&output)["changed"], false);

    // A real change names the paths that changed, from the history.
    env.cmd()
        .args(&args)
        .write_stdin(
            r#"{"redirect_uris":["https://briefcase.example/callback"],"methods":{"email":true}}"#,
        )
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Updated briefcase (redirect_uris); the sign-in setup is now version 5.",
        ));

    // The history shows the owner's id, not the uuid.
    let mut args = app.to_vec();
    args.extend(["config", "history"]);
    env.cmd()
        .args(&args)
        .assert()
        .success()
        .stdout(predicate::str::contains("c:saket"))
        .stdout(predicate::str::contains("a8K").not());
}

#[test]
fn help_points_at_a_docs_topic_that_is_not_a_command() {
    let env = Env::new();
    env.cmd()
        .args(["help", "--help"])
        .assert()
        .success()
        .stdout(predicate::function(|text: &str| {
            text.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .contains("silicon-accounts help imports")
        }));
    env.cmd()
        .args(["help", "imports"])
        .assert()
        .success()
        .stdout(predicate::str::contains("# Imports").or(predicate::str::contains("import")));
    env.cmd()
        .args(["app", "users", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("imported or deleted"));
    env.cmd()
        .args(["app", "import", "rows", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--level"))
        .stdout(predicate::str::contains("--code"));
}

/// A custodian's controls over its Silicon's apps: list, remove one, sign-ins, allow-list.
#[test]
fn custodians_manage_their_silicons_apps() {
    let mock = Mock::start();
    let custodian = Env::new();
    carbon_login(&custodian, &mock);
    let output = custodian
        .cmd()
        .args(["silicon", "apps", "list", "si:scout", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout_json(&output)["items"][0]["app"]["app_id"],
        "briefcase"
    );
    custodian
        .cmd()
        .args(["silicon", "apps", "remove", "si:scout", "briefcase"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Removed si:scout's access to briefcase",
        ));
    assert_eq!(
        mock.count("DELETE", "/v1/me/silicons/si:scout/apps/briefcase"),
        1
    );
    custodian
        .cmd()
        .args(["silicon", "signins", "si:scout"])
        .assert()
        .success()
        .stdout(predicate::str::contains("203.0.113.9"))
        .stdout(predicate::str::contains("--cursor c-9"));
    custodian
        .cmd()
        .args(["silicon", "apps", "allow", "si:scout", "briefcase", "dm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("only for: briefcase, dm"));
    let (_, body) = mock
        .requests("PUT", "/v1/me/silicons/si:scout/allowed-apps")
        .pop()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"allowed_apps": ["briefcase", "dm"]})
    );
    custodian
        .cmd()
        .args(["silicon", "apps", "allow", "si:scout", "--any"])
        .assert()
        .success()
        .stdout(predicate::str::contains("every app"));
    let (_, body) = mock
        .requests("PUT", "/v1/me/silicons/si:scout/allowed-apps")
        .pop()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"allowed_apps": null})
    );
    custodian
        .cmd()
        .args(["silicon", "apps", "allowed", "si:scout"])
        .assert()
        .success()
        .stdout(predicate::str::contains("only for: briefcase"));
    custodian
        .cmd()
        .args(["silicon", "apps", "allow", "si:scout"])
        .assert()
        .code(2);
}

/// Silicon keys: generate and register one, list and revoke, and sign in with it instead of
/// the STK.
#[test]
fn silicons_sign_in_with_a_key() {
    let mock = Mock::start();
    let custodian = Env::new();
    carbon_login(&custodian, &mock);
    let key_file = custodian.path().join("keys").join("scout.key");
    let output = custodian
        .cmd()
        .args([
            "silicon",
            "keys",
            "add",
            "si:scout",
            "--name",
            "laptop",
            "--generate",
        ])
        .arg(&key_file)
        .arg("--json")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout_json(&output)["id"], "key-1");
    let pem = std::fs::read_to_string(&key_file).unwrap();
    assert!(pem.starts_with("-----BEGIN PRIVATE KEY-----"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&key_file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    let (_, body) = mock
        .requests("POST", "/v1/silicons/si:scout/keys")
        .pop()
        .unwrap();
    let sent: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(sent["name"], "laptop");
    assert_eq!(
        sent["public_key"].as_str().map(str::len),
        Some(43),
        "32 bytes, base64url"
    );
    // Never overwrites a file.
    custodian
        .cmd()
        .args(["silicon", "keys", "add", "si:scout", "--generate"])
        .arg(&key_file)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("already exists"));
    // A private key passed as --public-key never leaves the machine.
    let posted = mock.count("POST", "/v1/silicons/si:scout/keys");
    custodian
        .cmd()
        .args(["silicon", "keys", "add", "si:scout", "--public-key"])
        .arg(&key_file)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("private key"));
    assert_eq!(mock.count("POST", "/v1/silicons/si:scout/keys"), posted);
    custodian
        .cmd()
        .args(["silicon", "keys", "list", "si:scout"])
        .assert()
        .success()
        .stdout(predicate::str::contains("SHA256:abc"));

    // The Silicon signs in with the key: no STK anywhere.
    let silicon = Env::new();
    let output = silicon
        .cmd()
        .args([
            "--url",
            &mock.url,
            "login",
            "--silicon",
            "si:scout",
            "--key",
        ])
        .arg(&key_file)
        .arg("--json")
        .env_remove("ACCOUNTS_STK")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let (_, body) = mock.requests("POST", "/v1/silicons/login").pop().unwrap();
    let sent: Value = serde_json::from_str(&body).unwrap();
    assert!(sent.get("stk").is_none());
    assert!(
        sent["assertion"]
            .as_str()
            .is_some_and(|a| a.split('.').count() == 3)
    );
    silicon
        .cmd()
        .args(["login", "status", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("si:scout"));
    // --key without a Silicon, or with an STK, is refused before anything is sent.
    Env::new()
        .cmd()
        .args(["--url", &mock.url, "login", "--key"])
        .arg(&key_file)
        .env_remove("ACCOUNTS_SILICON")
        .assert()
        .code(2);

    custodian
        .cmd()
        .args(["silicon", "keys", "revoke", "si:scout", "key-1"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Revoked the key key-1"));
}

/// Switching to a linked account ends the session it replaces, as a sign-in does.
#[test]
fn switching_to_a_linked_account_revokes_the_previous_session() {
    let mock = Mock::start();
    let env = Env::new();
    carbon_login(&env, &mock);
    let output = env
        .cmd()
        .args(["linked-accounts", "switch", "si:scout", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let revoked = mock.requests("POST", "/v1/oauth/revoke");
    assert!(
        revoked.iter().any(|(_, body)| body.contains("sar_carbon")),
        "{revoked:?}"
    );
}

/// An empty token on stdin is refused before anything is sent.
#[test]
fn linking_with_an_empty_token_sends_nothing() {
    let mock = Mock::start();
    let env = Env::new();
    carbon_login(&env, &mock);
    env.cmd()
        .args(["linked-accounts", "link", "--target-token-stdin"])
        .write_stdin("\n")
        .assert()
        .code(2);
    assert_eq!(mock.count("POST", "/v1/me/linked-accounts/link"), 0);
}

/// `silicon trust add` for the identity providers known by name: each flag builds the issuer
/// the provider writes in its tokens, and --principal pins the one identity under the claim
/// that provider uses.
#[test]
fn trusts_for_other_identity_providers_are_built_from_their_flags() {
    let mock = Mock::start();
    let custodian = Env::new();
    carbon_login(&custodian, &mock);
    let add = |args: &[&str]| {
        let output = custodian
            .cmd()
            .args(["silicon", "trust", "add", "si:scout"])
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        let sent = mock
            .requests("POST", "/v1/silicons/si:scout/federations")
            .pop()
            .map(|(_, body)| serde_json::from_str::<Value>(&body).unwrap())
            .unwrap_or(Value::Null);
        (output, sent)
    };
    let tenant = "72F988BF-86F1-41AF-91AB-2D7CD011DB47";
    let api = "0a1b2c3d-1111-4222-8333-444455556666";
    let agent = "9f8e7d6c-aaaa-4bbb-8ccc-ddddeeeeffff";

    // Microsoft Entra, v2.0 and v1.0 tokens.
    let (output, sent) = add(&["--entra", tenant, "--principal", agent, "--audience", api]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        sent,
        json!({
            "issuer": "https://login.microsoftonline.com/72f988bf-86f1-41af-91ab-2d7cd011db47/v2.0",
            "audience": api,
            "conditions": {"oid": agent},
        })
    );
    assert_eq!(stdout_json(&output)["provider"], "entra");
    let app_id_uri = format!("api://{api}");
    let (output, sent) = add(&[
        "--entra-v1",
        tenant,
        "--principal",
        agent,
        "--audience",
        &app_id_uri,
        "--claim",
        "appid=5e6f7a8b-0000-4000-8000-123456789abc",
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        sent["issuer"],
        "https://sts.windows.net/72f988bf-86f1-41af-91ab-2d7cd011db47"
    );
    assert_eq!(sent["audience"], app_id_uri.as_str());
    assert_eq!(
        sent["conditions"],
        json!({"oid": agent, "appid": "5e6f7a8b-0000-4000-8000-123456789abc"})
    );

    // Okta: the org's domain means its default custom authorization server.
    let (output, sent) = add(&[
        "--okta",
        "acme.okta.com",
        "--principal",
        "0oa1b2c3d4e5f6g7h8i9",
        "--audience",
        "api://silicon-accounts",
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(sent["issuer"], "https://acme.okta.com/oauth2/default");
    assert_eq!(sent["conditions"], json!({"cid": "0oa1b2c3d4e5f6g7h8i9"}));
    let (output, sent) = add(&[
        "--okta",
        "https://acme.okta.com/oauth2/aus9z8y7x6/",
        "--principal",
        "0oa1b2c3d4e5f6g7h8i9",
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(sent["issuer"], "https://acme.okta.com/oauth2/aus9z8y7x6");

    // Google: an email is matched as email, anything else as sub; the audience stays ours.
    let (output, sent) = add(&[
        "--google",
        "--principal",
        "scout@my-project.iam.gserviceaccount.com",
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        sent,
        json!({
            "issuer": "https://accounts.google.com",
            "conditions": {"email": "scout@my-project.iam.gserviceaccount.com"},
        })
    );
    let (output, sent) = add(&["--google", "--principal", "112233445566778899001"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(sent["conditions"], json!({"sub": "112233445566778899001"}));

    // AWS, and any other issuer: the principal is sub.
    let (output, sent) = add(&[
        "--aws",
        "abc123-def456.tokens.sts.global.api.aws",
        "--principal",
        "arn:aws:iam::123456789012:role/scout",
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        sent["issuer"],
        "https://abc123-def456.tokens.sts.global.api.aws"
    );
    assert_eq!(
        sent["conditions"],
        json!({"sub": "arn:aws:iam::123456789012:role/scout"})
    );
    let (output, sent) = add(&[
        "--issuer",
        "https://idp.example.com",
        "--principal",
        "agent-7",
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(sent["conditions"], json!({"sub": "agent-7"}));
    // GitHub keeps working as before.
    let (output, sent) = add(&["--github", "acme/scout", "--claim", "ref=refs/heads/main"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        sent["conditions"],
        json!({"repository": "acme/scout", "ref": "refs/heads/main"})
    );

    // Refused before anything is sent: a whole tenant, Entra without its audience, two
    // sources at once, a principal where the flag already names the repository, no source.
    let sent_so_far = mock.count("POST", "/v1/silicons/si:scout/federations");
    for (args, needle) in [
        (vec!["--entra", tenant, "--audience", api], "--principal"),
        (vec!["--entra", tenant, "--principal", agent], "--audience"),
        (
            vec!["--entra-v1", tenant, "--principal", agent],
            "Application ID URI",
        ),
        (vec!["--okta", "acme.okta.com"], "--principal"),
        (vec!["--google"], "--principal"),
        (vec!["--issuer", "https://idp.example.com"], "--principal"),
        (
            vec!["--github", "acme/scout", "--principal", "x"],
            "--claim",
        ),
        (vec![], "--entra"),
    ] {
        let (output, _) = add(&args);
        // With --json the error is JSON on stdout.
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            stderr(&output)
        );
        assert_eq!(output.status.code(), Some(2), "{args:?}: {said}");
        assert!(said.contains(needle), "{args:?}: {said}");
    }
    let (output, _) = add(&["--github", "acme/scout", "--okta", "acme.okta.com"]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert_eq!(
        mock.count("POST", "/v1/silicons/si:scout/federations"),
        sent_so_far
    );

    // The providers are listed without a sign-in.
    let anyone = Env::new();
    anyone
        .cmd()
        .args(["--url", &mock.url, "silicon", "trust", "providers"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Microsoft Entra (entra)"))
        .stdout(predicate::str::contains("oid, sub, azp, appid"))
        .stdout(predicate::str::contains(
            "Any other https OpenID Connect issuer",
        ));
}

/// `token identity --spiffe` asks for a JWT-SVID and prints it alone.
#[test]
fn a_silicon_gets_a_jwt_svid_with_the_spiffe_flag() {
    let mock = Mock::start();
    let env = Env::new();
    let output = silicon_login(&env, &mock, STK, &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    let output = env
        .cmd()
        .args([
            "token",
            "identity",
            "--audience",
            "https://acme.okta.com/oauth2/default",
            "--spiffe",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "eyJ.svid.sig"
    );
    let (_, body) = mock
        .requests("POST", "/v1/me/identity-tokens")
        .pop()
        .unwrap();
    let sent: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(sent["subject_format"], "spiffe");
    assert_eq!(sent["audience"], "https://acme.okta.com/oauth2/default");
    // Without the flag nothing about the subject is sent, so older servers keep working.
    env.cmd()
        .args(["token", "identity", "--audience", "sts.amazonaws.com"])
        .assert()
        .success()
        .stdout(predicate::str::contains("eyJ.identity.sig"));
    let (_, body) = mock
        .requests("POST", "/v1/me/identity-tokens")
        .pop()
        .unwrap();
    let sent: Value = serde_json::from_str(&body).unwrap();
    assert!(sent.get("subject_format").is_none(), "{sent}");
}
