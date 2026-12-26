//! Which Silicon Accounts a command talks to: one setting, the names before 0.9 refused, and
//! nothing saved for one address ever sent to another.

#![allow(clippy::unwrap_used)]

mod support;

use predicates::prelude::*;
use serde_json::{Value, json};
use support::{CARBON_EMAIL, Env, Mock, STK, stdout_json};

const DEFAULT: &str = "https://backend.accounts.teamofsilicons.com";
const OLD_SITE: &str = "https://accounts.teamofsilicons.com";
const FLAG: &str = "--accounts-backend-url";
const VARIABLE: &str = "SILICON_ACCOUNTS_BACKEND_URL";

/// What `config get accounts-backend-url` says: (address, where it came from).
fn address(command: &mut assert_cmd::Command) -> (String, String) {
    let output = command
        .args(["config", "get", "accounts-backend-url", "--json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let json = stdout_json(&output);
    let text = |key: &str| json[key].as_str().unwrap().to_owned();
    (text("value"), text("source"))
}

fn pair(address: &str, source: &str) -> (String, String) {
    (address.to_owned(), source.to_owned())
}

/// Writes what CLI 0.8 left in a home signed in at the account site; returns the session file.
fn earlier_sign_in(env: &Env) -> (std::path::PathBuf, String) {
    let session = json!({
        "url": OLD_SITE, "access_token": "at-earlier", "refresh_token": "sar_earlier",
        "expires_at": "2099-01-01T00:00:00Z", "refresh_expires_at": "2099-01-01T00:00:00Z",
        "kind": "silicon", "account": { "uuid": "b9Z", "id": "si:scout", "display_name": "Scout" },
        "signed_in_at": "2026-12-01T00:00:00Z", "method": "silicon_stk"
    })
    .to_string();
    std::fs::create_dir_all(env.state_file("apps")).unwrap();
    std::fs::write(env.state_file("session.json"), &session).unwrap();
    std::fs::write(
        env.state_file("apps/briefcase.json"),
        json!({ "app_id": "briefcase", "name": "Briefcase", "app_secret": "sa_app_earlier", "url": OLD_SITE })
            .to_string(),
    )
    .unwrap();
    (env.state_file("session.json"), session)
}

fn sent_nothing_of(mock: &Mock, secret: &str) {
    let state = mock.state.lock().unwrap();
    for (method, path, authorization, body) in &state.requests {
        assert!(
            !authorization.as_deref().unwrap_or("").contains(secret) && !body.contains(secret),
            "{method} {path} carried {secret}"
        );
    }
}

#[test]
fn the_flag_wins_over_the_variable_the_saved_setting_and_the_default() {
    let env = Env::new();
    assert_eq!(address(&mut env.cmd()), pair(DEFAULT, "default"));

    env.cmd()
        .args([
            "config",
            "set",
            "accounts-backend-url",
            "https://saved.example/",
        ])
        .assert()
        .success();
    assert_eq!(
        address(&mut env.cmd()),
        pair("https://saved.example", "config")
    );
    assert_eq!(
        address(env.cmd().env(VARIABLE, "https://variable.example")),
        pair(
            "https://variable.example",
            "env:SILICON_ACCOUNTS_BACKEND_URL"
        )
    );
    assert_eq!(
        address(
            env.cmd()
                .env(VARIABLE, "https://variable.example")
                .args([FLAG, "https://flag.example"])
        ),
        pair("https://flag.example", "flag")
    );

    env.cmd()
        .args(["config", "unset", "accounts-backend-url"])
        .assert()
        .success();
    assert_eq!(address(&mut env.cmd()), pair(DEFAULT, "default"));
}

#[test]
fn the_names_before_0_9_are_answered_but_never_used() {
    let mock = Mock::start();
    let env = Env::new();
    let refused = |command: &mut assert_cmd::Command| {
        command
            .assert()
            .code(2)
            .stderr(predicate::str::contains("no longer used"))
            .stderr(predicate::str::contains("accounts-backend-url"));
    };
    refused(
        env.cmd()
            .env("ACCOUNTS_URL", &mock.url)
            .args(["id", "available", "c:free"]),
    );
    refused(
        env.cmd()
            .args(["--url", &mock.url, "id", "available", "c:free"]),
    );
    refused(env.cmd().args(["config", "set", "url", &mock.url]));
    refused(env.cmd().args(["config", "get", "url"]));

    let config = env.state_file("config.json");
    std::fs::create_dir_all(env.state_file("")).unwrap();
    std::fs::write(&config, json!({ "url": mock.url }).to_string()).unwrap();
    refused(env.cmd().args(["id", "available", "c:free"]));
    assert!(mock.state.lock().unwrap().requests.is_empty());

    // The new setting is enough, and an older CLI still finds its own.
    env.cmd()
        .args(["config", "set", "accounts-backend-url", &mock.url])
        .assert()
        .success();
    env.cmd()
        .args(["id", "available", "c:free"])
        .assert()
        .success();
    let saved: Value = serde_json::from_slice(&std::fs::read(&config).unwrap()).unwrap();
    assert_eq!(saved["url"], mock.url);

    // The address everybody had is not a choice of another Accounts.
    let env = Env::new();
    assert_eq!(
        address(env.cmd().env("ACCOUNTS_URL", format!("{OLD_SITE}/"))),
        pair(DEFAULT, "default")
    );
}

#[test]
fn an_earlier_sign_in_is_neither_used_nor_changed() {
    let mock = Mock::start();
    let env = Env::at(&mock);
    let (file, before) = earlier_sign_in(&env);

    let output = env.cmd().args(["whoami", "--json"]).output().unwrap();
    assert_eq!(output.status.code(), Some(3));
    let error = &stdout_json(&output)["error"];
    assert_eq!(error["code"], "not_signed_in");
    let message = error["message"].as_str().unwrap();
    assert!(
        message.contains(OLD_SITE) && message.contains("sign in once more"),
        "{message}"
    );
    env.cmd()
        .args(["app", "--app-id", "briefcase", "show"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("an earlier version saved"));

    // The same at the address the CLI uses by itself (nothing is sent: there is no sign-in).
    let default = Env::new();
    earlier_sign_in(&default);
    let output = default
        .cmd()
        .args(["login", "status", "--json"])
        .output()
        .unwrap();
    let status = stdout_json(&output);
    assert_eq!(status["authenticated"], false);
    assert_eq!(status["session_url"], OLD_SITE);

    // Signing in and out here leaves the earlier files as they were.
    env.cmd()
        .args(["login", "--silicon", "si:scout", "--stk-stdin"])
        .write_stdin(STK)
        .assert()
        .success();
    env.cmd().arg("whoami").assert().success();
    env.cmd().arg("logout").assert().success();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    assert!(env.state_file("apps/briefcase.json").exists());
    sent_nothing_of(&mock, "at-earlier");
    sent_nothing_of(&mock, "sar_earlier");
    sent_nothing_of(&mock, "sa_app_earlier");
}

#[test]
fn an_earlier_custodian_request_keeps_its_token() {
    let mock = Mock::start();
    let env = Env::at(&mock);
    std::fs::create_dir_all(env.state_file("requests")).unwrap();
    std::fs::write(
        env.state_file("requests/req-1.json"),
        json!({
            "request_id": "req-1", "request_token": "sarq_earlier", "silicon_uuid": "b9Z",
            "silicon_id": "si:scout", "custodian": "c:saket", "url": OLD_SITE,
            "created_at": "2026-12-20T00:00:00Z"
        })
        .to_string(),
    )
    .unwrap();
    env.cmd()
        .args(["silicon", "request", "status", "req-1"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains(OLD_SITE))
        .stderr(predicate::str::contains("--token"));
    assert!(mock.state.lock().unwrap().requests.is_empty());
    assert!(env.state_file("requests/req-1.json").exists());
}

#[test]
fn each_address_has_its_own_sign_in() {
    let (one, two) = (Mock::start(), Mock::start());
    let env = Env::new();
    env.cmd()
        .args([
            FLAG,
            &one.url,
            "login",
            "--silicon",
            "si:scout",
            "--stk-stdin",
        ])
        .write_stdin(STK)
        .assert()
        .success();
    // Not signed in at the other one, which hears nothing of the first.
    env.cmd()
        .args([FLAG, &two.url, "whoami"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains(format!(
            "silicon-accounts --accounts-backend-url {} login",
            two.url
        )));
    assert!(two.state.lock().unwrap().requests.is_empty());

    env.cmd()
        .args([FLAG, &two.url, "login", "--email", CARBON_EMAIL])
        .assert()
        .success();
    env.cmd()
        .args([
            FLAG,
            &two.url,
            "login",
            "--email",
            CARBON_EMAIL,
            "--code",
            "123456",
        ])
        .assert()
        .success();
    let whoami = |mock: &Mock| {
        let output = env
            .cmd()
            .args([FLAG, &mock.url, "whoami", "--json"])
            .output()
            .unwrap();
        stdout_json(&output)["id"].clone()
    };
    assert_eq!(whoami(&one), "si:scout");
    assert_eq!(whoami(&two), "c:saket");
    sent_nothing_of(&two, "at-1");
    sent_nothing_of(&one, "at-carbon");

    // Signing out of one keeps the other.
    env.cmd()
        .args([FLAG, &two.url, "logout"])
        .assert()
        .success();
    assert!(!env.saved_file(&two, "session.json").exists());
    assert_eq!(whoami(&one), "si:scout");
}

#[test]
fn plain_http_is_only_for_this_machine() {
    let env = Env::new();
    for command in [
        vec![
            "config",
            "set",
            "accounts-backend-url",
            "http://accounts.example",
        ],
        vec![FLAG, "http://accounts.example", "id", "available", "c:free"],
    ] {
        env.cmd()
            .args(&command)
            .assert()
            .code(2)
            .stderr(predicate::str::contains("https"));
    }
    for local in ["http://localhost:8589", "http://127.0.0.1:8589"] {
        env.cmd()
            .args(["config", "set", "accounts-backend-url", local])
            .assert()
            .success();
        assert_eq!(address(&mut env.cmd()), pair(local, "config"));
    }
}
