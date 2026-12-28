//! Docs bundled into the binary (`silicon-accounts docs [topic]`), so they always match the CLI.

/// (topic, one-line summary, content)
pub const TOPICS: &[(&str, &str, &str)] = &[
    (
        "work-accounts",
        "Work identities, linking, account selection and org access",
        include_str!("../docs/work-accounts.md"),
    ),
    (
        "getting-started",
        "Sign in, check who you are, and the first commands to run",
        include_str!("../docs/getting-started.md"),
    ),
    (
        "silicons",
        "How a Silicon gets an account, signs in, signs into apps, and runs in CI and the cloud",
        include_str!("../docs/silicons.md"),
    ),
    (
        "custodians",
        "Being a Silicon's custodian: accept, rotate STKs, transfer, delete",
        include_str!("../docs/custodians.md"),
    ),
    (
        "apps",
        "Add sign-in to an app: hosted pages, iframe, snippet, tokens, user base",
        include_str!("../docs/apps.md"),
    ),
    (
        "proofs",
        "User verification and App verification proofs: issue, verify, refresh, revoke",
        include_str!("../docs/proofs.md"),
    ),
    (
        "webhooks",
        "An app's webhooks and event stream: events, signatures, retries, replay",
        include_str!("../docs/webhooks.md"),
    ),
    (
        "imports",
        "Bring an app's existing users: columns, matching, outcomes",
        include_str!("../docs/imports.md"),
    ),
    (
        "ids",
        "uuid vs c:id / si:id, id rules, reservations, membership ids",
        include_str!("../docs/ids.md"),
    ),
    (
        "troubleshooting",
        "Exit codes, error codes and how to fix the common ones",
        include_str!("../docs/troubleshooting.md"),
    ),
    (
        "links",
        "GitHub repo, online docs, the Rust package",
        include_str!("../docs/links.md"),
    ),
];

/// The content of a topic (accepts a few aliases).
pub fn find(topic: &str) -> Option<(&'static str, &'static str)> {
    let wanted = topic.trim().to_ascii_lowercase().replace([' ', '_'], "-");
    let wanted = match wanted.as_str() {
        "start" | "getting" | "intro" | "login" | "quickstart" => "getting-started",
        "silicon" | "stk" | "ci" | "federation" | "trust" | "cloud" | "identity-tokens" => {
            "silicons"
        }
        "custodian" | "transfer" => "custodians",
        "app" | "sign-in" | "signin" | "oauth" | "tokens" => "apps",
        "proof" | "user_verification" | "app_verification" | "app-verification"
        | "user-verification" => "proofs",
        "webhook" | "events" => "webhooks",
        "import" => "imports",
        "id" | "uuid" | "identifiers" => "ids",
        "errors" | "exit-codes" | "help" => "troubleshooting",
        "link" | "repo" | "github" | "crate" => "links",
        other => other,
    };
    TOPICS
        .iter()
        .find(|(name, _, _)| *name == wanted)
        .map(|(name, _, content)| (*name, *content))
}

/// The topic list as text.
pub fn index() -> String {
    let width = TOPICS.iter().map(|(n, _, _)| n.len()).max().unwrap_or(0);
    let mut text = String::from("Bundled docs (silicon-accounts docs <topic>):\n\n");
    for (name, summary, _) in TOPICS {
        text.push_str(&format!("  {name:<width$}  {summary}\n"));
    }
    text.push_str(&format!("\nOnline: {}\n", crate::endpoints::DOCS_SITE));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_topic_has_content_and_aliases_resolve() {
        for (name, summary, content) in TOPICS {
            assert!(!summary.is_empty());
            assert!(content.starts_with("# "), "{name} must start with a title");
            assert!(content.len() > 400, "{name} is too short");
            // Names of settings and addresses, not prose.
            let content = content
                .replace("accounts-backend-url", "")
                .replace("backend.accounts.", "")
                .replace("{home}/.accounts/backends/", "");
            for banned in [
                "organisation",
                "frontend",
                "backend",
                " AI ",
                "human",
                "Human",
            ] {
                assert!(
                    !content.contains(banned),
                    "{name} uses banned vocabulary `{banned}`"
                );
            }
        }
        assert_eq!(find("silicon").map(|(n, _)| n), Some("silicons"));
        for alias in [
            "App verification",
            "User verification",
            "App verification",
            "User verification",
        ] {
            assert_eq!(find(alias).map(|(n, _)| n), Some("proofs"));
        }
        assert!(find("nope").is_none());
    }
}
