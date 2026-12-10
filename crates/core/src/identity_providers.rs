//! The outside identity providers Silicon Accounts knows by name.
//!
//! Any https OpenID Connect issuer with discovery can be trusted for a Silicon (see
//! [`crate::federation`]). For the providers listed here the service also knows what their
//! tokens look like, so it can do two more things when a trust is added:
//!
//! - **Refuse a trust that would let in more than one identity.** One issuer usually serves
//!   many identities: every job on GitHub, every application and agent in a Microsoft Entra
//!   tenant, every service account at Google. A trust for such an issuer must pin one of the
//!   provider's *scoping claims* ([`Provider::scoping_claims`]).
//! - **Refuse a trust that could never work.** A Microsoft Entra issuer that names the tenant
//!   by domain instead of by ID, an Entra trust that keeps our own URL as its audience, or
//!   Okta's org authorization server (whose access tokens only Okta can verify) would be
//!   accepted as a generic issuer and then fail at every sign-in.
//!
//! A provider is recognised from the issuer alone ([`detect`]), so the API needs no new field:
//! `POST /v1/silicons/{id}/federations` takes the same `issuer`, `audience` and `conditions`
//! for every issuer, and the trust it returns says which provider it is (`provider`).
//! `GET /v1/federation/providers` lists them.
//!
//! What each entry says about a provider's tokens comes from that provider's documentation
//! (linked in the docs page each entry names), not from live tokens of every kind.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use url::Url;
use uuid::Uuid;

/// GitHub Actions' issuer.
pub const GITHUB_ACTIONS_ISSUER: &str = "https://token.actions.githubusercontent.com";
/// GitLab.com's issuer (self-managed GitLab uses its own URL).
pub const GITLAB_ISSUER: &str = "https://gitlab.com";
/// The issuer of Google service-account ID tokens.
pub const GOOGLE_ISSUER: &str = "https://accounts.google.com";
/// The prefix of the issuer of Google Cloud agent identities (one per organization or project).
pub const GOOGLE_AGENT_ISSUER_PREFIX: &str = "https://sts.googleapis.com/v1/";
/// The hosts of Microsoft Entra's v2.0 issuers (`https://{host}/{tenant id}/v2.0`): the
/// global cloud, US Government and China (21Vianet).
pub const ENTRA_V2_HOSTS: &[&str] = &[
    "login.microsoftonline.com",
    "login.microsoftonline.us",
    "login.partner.microsoftonline.cn",
];
/// The hosts of Microsoft Entra's v1.0 issuers (`https://{host}/{tenant id}/`).
pub const ENTRA_V1_HOSTS: &[&str] = &["sts.windows.net", "sts.chinacloudapi.cn"];
/// The host suffixes of Okta orgs. An org on a custom domain is not recognised; it is trusted
/// as any other OIDC issuer.
pub const OKTA_HOST_SUFFIXES: &[&str] = &[
    ".okta.com",
    ".oktapreview.com",
    ".okta-emea.com",
    ".okta-gov.com",
    ".okta.mil",
];
/// The host suffix of an AWS account's outbound identity federation issuer.
pub const AWS_HOST_SUFFIX: &str = ".tokens.sts.global.api.aws";

/// One identity provider the service knows by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Provider {
    /// Its id in the API (`provider` of a trust) and the CLI flag (`--entra`, `--okta`, …).
    pub id: &'static str,
    /// Its name for people.
    pub name: &'static str,
    /// What its issuer looks like.
    pub issuer_format: &'static str,
    /// Who shares one issuer: "every … can get a token from this issuer".
    pub shared_by: &'static str,
    /// The claims of which a trust must pin at least one.
    pub scoping_claims: &'static [&'static str],
    /// What those claims name: "so one condition must name …".
    pub scoping_names: &'static str,
    /// What the `aud` of its tokens is.
    pub audience: &'static str,
    /// How a workload gets a token to exchange.
    pub token: &'static str,
    /// The arguments of `silicon-accounts silicon trust add <si:id>` that trust it.
    pub trust_example: &'static str,
    /// The docs page (relative to the docs URL) that sets it up end to end.
    pub docs: &'static str,
}

/// Every provider, in the order they are listed.
pub const PROVIDERS: &[Provider] = &[
    Provider {
        id: "github",
        name: "GitHub Actions",
        issuer_format: GITHUB_ACTIONS_ISSUER,
        shared_by: "GitHub Actions job",
        scoping_claims: &[
            "sub",
            "repository",
            "repository_id",
            "repository_owner",
            "repository_owner_id",
            "job_workflow_ref",
        ],
        scoping_names: "the repository, the project or their owner",
        audience: "any value the job asks for; by default the Silicon Accounts URL",
        token: "a job with `permissions: id-token: write` asks GitHub for it (`silicon-accounts login --federated --github-actions`)",
        trust_example: "--github <owner/repo>",
        docs: "start/ci-and-cloud.md#2-sign-in-from-github-actions",
    },
    Provider {
        id: "gitlab",
        name: "GitLab CI",
        issuer_format: GITLAB_ISSUER,
        shared_by: "GitLab job",
        scoping_claims: &[
            "sub",
            "project_path",
            "project_id",
            "namespace_path",
            "namespace_id",
        ],
        scoping_names: "the repository, the project or their owner",
        audience: "the `aud` of the job's `id_tokens` entry; by default the Silicon Accounts URL",
        token: "the job declares it under `id_tokens:` and reads it from that variable",
        trust_example: "--gitlab <group/project>",
        docs: "start/ci-and-cloud.md#3-sign-in-from-gitlab-ci",
    },
    Provider {
        id: "entra",
        name: "Microsoft Entra",
        issuer_format: "https://login.microsoftonline.com/<tenant id>/v2.0 (v2.0 tokens) or https://sts.windows.net/<tenant id>/ (v1.0 tokens)",
        shared_by: "application and agent identity in this Microsoft Entra tenant",
        scoping_claims: &["oid", "sub", "azp", "appid"],
        scoping_names: "the one agent identity or application that may sign in",
        audience: "the API app registration the token was asked for: its client ID in v2.0 tokens; in v1.0 tokens the Application ID URI (api://<client id>) or client ID the request named",
        token: "the agent identity or application asks Entra's token endpoint for `<Application ID URI>/.default` with the client credentials grant",
        trust_example: "--entra <tenant id> --principal <object id of the agent identity or application> --audience <client ID of the API app registration>",
        docs: "start/agent-identity-providers.md#microsoft-entra",
    },
    Provider {
        id: "okta",
        name: "Okta",
        issuer_format: "https://<your Okta domain>/oauth2/<authorization server id> (a custom authorization server, such as /oauth2/default)",
        shared_by: "app and AI agent that this Okta authorization server gives tokens to",
        scoping_claims: &["cid", "sub"],
        scoping_names: "the one service app or AI agent that may sign in (its client ID, which Okta puts in `cid`)",
        audience: "the Audience set on the custom authorization server",
        token: "a service app asks the authorization server's /v1/token for a custom scope with the client credentials grant, which Okta allows only in an org with its NHI Authentication Tokens subscription",
        trust_example: "--okta <your Okta domain> --principal <client ID of the app or AI agent>",
        docs: "start/agent-identity-providers.md#okta",
    },
    Provider {
        id: "google",
        name: "Google Cloud service account",
        issuer_format: GOOGLE_ISSUER,
        shared_by: "Google service account and Google user",
        scoping_claims: &["sub", "email"],
        scoping_names: "the one service account that may sign in (its unique ID in `sub`, or its email)",
        audience: "any value the workload asks for; by default the Silicon Accounts URL",
        token: "the workload asks the metadata server (or IAM Credentials `generateIdToken`) for an ID token with the trust's audience",
        trust_example: "--google --principal <the service account's unique ID or email>",
        docs: "start/agent-identity-providers.md#google-cloud",
    },
    Provider {
        id: "google-agent",
        name: "Google Cloud agent identity",
        issuer_format: "https://sts.googleapis.com/v1/organizations/<organization id>/locations/global/workloadIdentityPools/<trust domain> (or …/projects/<project number>/…)",
        shared_by: "agent in this Google Cloud organization or project",
        scoping_claims: &["sub"],
        scoping_names: "the one agent that may sign in (its SPIFFE ID in `sub`)",
        audience: "any value the agent asks for; by default the Silicon Accounts URL",
        token: "the agent asks for an ID token with the trust's audience (`fetch_id_token_credentials(audience=…)`)",
        trust_example: "--issuer <the agent pool's issuer> --principal <the agent's SPIFFE ID>",
        docs: "start/agent-identity-providers.md#google-cloud",
    },
    Provider {
        id: "aws",
        name: "AWS",
        issuer_format: "https://<id>.tokens.sts.global.api.aws (the AWS account's own issuer, shown when outbound identity federation is enabled)",
        shared_by: "IAM role and user in this AWS account that may call sts:GetWebIdentityToken",
        scoping_claims: &["sub"],
        scoping_names: "the one IAM role that may sign in (its ARN in `sub`)",
        audience: "any value the workload asks for; by default the Silicon Accounts URL",
        token: "the workload calls `aws sts get-web-identity-token --audience <the trust's audience> --signing-algorithm RS256`",
        trust_example: "--aws <the AWS account's issuer URL> --principal <IAM role ARN>",
        docs: "start/agent-identity-providers.md#aws",
    },
];

impl Provider {
    /// The provider as `GET /v1/federation/providers` shows it.
    pub fn view(&self, docs_url: &str) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "issuer": self.issuer_format,
            "scoping_claims": self.scoping_claims,
            "scoping_names": self.scoping_names,
            "audience": self.audience,
            "token": self.token,
            "trust_example": format!(
                "silicon-accounts silicon trust add <si:id> {}",
                self.trust_example
            ),
            "docs": docs_link(docs_url, self.docs),
        })
    }

    /// Why a trust for this provider must pin one of its scoping claims.
    fn scoping_problem(&self) -> String {
        format!(
            "every {} can get a token from this issuer, so one condition must name {}: one of {}",
            self.shared_by,
            self.scoping_names,
            self.scoping_claims.join(", ")
        )
    }
}

/// A docs page as an absolute link: `{docs_url}/{page without .md}`.
fn docs_link(docs_url: &str, page: &str) -> String {
    let (path, anchor) = page.split_once('#').unwrap_or((page, ""));
    let path = path.trim_end_matches(".md");
    let base = docs_url.trim_end_matches('/');
    if anchor.is_empty() {
        format!("{base}/{path}")
    } else {
        format!("{base}/{path}#{anchor}")
    }
}

/// The provider with this id.
pub fn by_id(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.id == id)
}

fn host_of(issuer: &str) -> Option<(Url, String)> {
    let url = Url::parse(issuer.trim()).ok()?;
    let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    Some((url, host))
}

fn segments(url: &Url) -> Vec<&str> {
    url.path().split('/').filter(|s| !s.is_empty()).collect()
}

/// The provider whose issuer this is (`None`: any other OIDC issuer). Only the issuer decides:
/// its host, and for the fixed issuers the whole URL.
pub fn detect(issuer: &str) -> Option<&'static Provider> {
    let normal = issuer.trim().trim_end_matches('/');
    let id = if normal == GITHUB_ACTIONS_ISSUER {
        "github"
    } else if normal == GITLAB_ISSUER {
        "gitlab"
    } else if normal == GOOGLE_ISSUER {
        "google"
    } else if normal.starts_with(GOOGLE_AGENT_ISSUER_PREFIX) {
        "google-agent"
    } else {
        let (_, host) = host_of(normal)?;
        if ENTRA_V2_HOSTS.contains(&host.as_str()) || ENTRA_V1_HOSTS.contains(&host.as_str()) {
            "entra"
        } else if OKTA_HOST_SUFFIXES.iter().any(|s| host.ends_with(s)) {
            "okta"
        } else if host.ends_with(AWS_HOST_SUFFIX) {
            "aws"
        } else {
            return None;
        }
    };
    by_id(id)
}

/// The version of the tokens a Microsoft Entra issuer signs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntraVersion {
    /// `https://sts.windows.net/{tenant}/`.
    V1,
    /// `https://login.microsoftonline.com/{tenant}/v2.0`.
    V2,
}

impl EntraVersion {
    /// `1.0` or `2.0`, as Entra's `ver` claim says it.
    pub fn as_str(self) -> &'static str {
        match self {
            EntraVersion::V1 => "1.0",
            EntraVersion::V2 => "2.0",
        }
    }
}

/// A well-formed Microsoft Entra issuer: its tenant ID and token version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntraIssuer {
    /// The tenant ID (a GUID, lowercase).
    pub tenant: String,
    pub version: EntraVersion,
    host: String,
}

impl EntraIssuer {
    /// The issuer of the same tenant's other token version, for the global cloud and China
    /// (the clouds whose v1.0 and v2.0 hosts pair one to one).
    pub fn sibling(&self) -> Option<String> {
        match (self.host.as_str(), self.version) {
            ("login.microsoftonline.com", EntraVersion::V2) => {
                Some(format!("https://sts.windows.net/{}", self.tenant))
            }
            ("sts.windows.net", EntraVersion::V1) => Some(format!(
                "https://login.microsoftonline.com/{}/v2.0",
                self.tenant
            )),
            ("login.partner.microsoftonline.cn", EntraVersion::V2) => {
                Some(format!("https://sts.chinacloudapi.cn/{}", self.tenant))
            }
            ("sts.chinacloudapi.cn", EntraVersion::V1) => Some(format!(
                "https://login.partner.microsoftonline.cn/{}/v2.0",
                self.tenant
            )),
            _ => None,
        }
    }
}

/// Reads a Microsoft Entra issuer, or says why it can't be one that Entra puts in a token.
pub fn entra_issuer(issuer: &str) -> Result<EntraIssuer, String> {
    let wrong_shape = || {
        format!(
            "Microsoft Entra signs v2.0 tokens as https://login.microsoftonline.com/<tenant id>/v2.0 and v1.0 tokens as https://sts.windows.net/<tenant id>/; '{}' is neither",
            issuer.trim()
        )
    };
    let (url, host) = host_of(issuer).ok_or_else(wrong_shape)?;
    let parts = segments(&url);
    let (tenant, version) = if ENTRA_V2_HOSTS.contains(&host.as_str()) {
        match parts.as_slice() {
            [tenant, v] if v.eq_ignore_ascii_case("v2.0") => (*tenant, EntraVersion::V2),
            _ => return Err(wrong_shape()),
        }
    } else if ENTRA_V1_HOSTS.contains(&host.as_str()) {
        match parts.as_slice() {
            [tenant] => (*tenant, EntraVersion::V1),
            _ => return Err(wrong_shape()),
        }
    } else {
        return Err(wrong_shape());
    };
    let is_guid = tenant.len() == 36 && Uuid::parse_str(tenant).is_ok();
    if !is_guid {
        return Err(format!(
            "Microsoft Entra tokens name the tenant by its ID (a GUID like 72f988bf-86f1-41af-91ab-2d7cd011db47), never by a domain name, 'common' or 'organizations'; '{tenant}' is not a tenant ID"
        ));
    }
    Ok(EntraIssuer {
        tenant: tenant.to_ascii_lowercase(),
        version,
        host,
    })
}

/// Why an Okta issuer can't be trusted (`None`: it can): only a custom authorization server
/// (`/oauth2/{id}`) signs access tokens anyone but Okta may verify.
fn okta_problem(issuer: &str) -> Option<String> {
    let (url, _) = host_of(issuer)?;
    match segments(&url).as_slice() {
        [oauth2, id] if *oauth2 == "oauth2" && !id.is_empty() => None,
        [] => Some(format!(
            "'{0}' is Okta's org authorization server, and only Okta can verify the access tokens it signs. Use a custom authorization server, which is what gives an app or AI agent a token without a user: {0}/oauth2/default, or {0}/oauth2/<authorization server id>",
            issuer.trim().trim_end_matches('/')
        )),
        _ => Some(format!(
            "an Okta issuer is https://<your Okta domain>/oauth2/<authorization server id> (for the default custom authorization server, /oauth2/default); '{}' is not",
            issuer.trim()
        )),
    }
}

/// What is wrong with a trust for `provider`, as (field, message) pairs for a 422. `issuer` is
/// normalized (no trailing `/`), `default_audience` is the audience a trust gets when none is
/// given (our public URL), and `conditions` are the validated conditions (when there are none,
/// the caller already says so).
pub fn problems(
    provider: &Provider,
    issuer: &str,
    audience: &str,
    default_audience: &str,
    conditions: &BTreeMap<String, String>,
) -> Vec<(&'static str, String)> {
    let mut found = Vec::new();
    match provider.id {
        "entra" => {
            if let Err(why) = entra_issuer(issuer) {
                found.push(("issuer", why));
            }
            if audience == default_audience {
                found.push((
                    "audience",
                    format!(
                        "Microsoft Entra never signs a token whose aud is '{default_audience}': a token's aud is the API app registration it was asked for. Pass that app registration's client ID (v2.0 tokens), or what the token was asked for, its Application ID URI such as api://<client id> or its client ID (v1.0 tokens)"
                    ),
                ));
            }
        }
        "okta" => {
            if let Some(why) = okta_problem(issuer) {
                found.push(("issuer", why));
            }
        }
        _ => {}
    }
    if !conditions.is_empty()
        && !conditions
            .keys()
            .any(|k| provider.scoping_claims.contains(&k.as_str()))
    {
        found.push(("conditions", provider.scoping_problem()));
    }
    found
}

/// When a token's issuer has no trust, but the Silicon trusts the same Microsoft Entra tenant
/// for the other token version: what happened and what to do. `trusted` are the issuers of
/// the Silicon's live trusts.
pub fn entra_version_mismatch(token_issuer: &str, trusted: &[String]) -> Option<(String, String)> {
    let token = entra_issuer(token_issuer).ok()?;
    let sibling = token.sibling()?;
    if !trusted
        .iter()
        .any(|t| t.trim().trim_end_matches('/') == sibling)
    {
        return None;
    }
    let (got, wanted) = match token.version {
        EntraVersion::V1 => ("1.0", "2.0"),
        EntraVersion::V2 => ("2.0", "1.0"),
    };
    let message = format!(
        "this is a v{got} Microsoft Entra token (issuer {}), and the trust for tenant {} is for v{wanted} tokens",
        token_issuer.trim(),
        token.tenant
    );
    let hint = match token.version {
        EntraVersion::V1 => "Entra signs v1.0 tokens for an API whose app registration has requestedAccessTokenVersion unset or 1. Either set it to 2 (`az rest --method PATCH --uri https://graph.microsoft.com/v1.0/applications/<object id of the API app registration> --body '{\"api\":{\"requestedAccessTokenVersion\":2}}'`) and ask for a new token, or trust v1.0 tokens instead: `silicon-accounts silicon trust add <si:id> --entra-v1 <tenant id> --principal <object id> --audience <the aud of the token: the Application ID URI it was asked for, such as api://<API client id>>`.".to_string(),
        EntraVersion::V2 => "Entra signs v2.0 tokens for an API whose app registration has requestedAccessTokenVersion 2. Trust v2.0 tokens instead: `silicon-accounts silicon trust add <si:id> --entra <tenant id> --principal <object id> --audience <the API's client ID>`.".to_string(),
    };
    Some((message, hint))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TENANT: &str = "72f988bf-86f1-41af-91ab-2d7cd011db47";
    const OURS: &str = "https://accounts.teamofsilicons.com";

    fn conditions(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn detected(issuer: &str) -> Option<&'static str> {
        detect(issuer).map(|p| p.id)
    }

    #[test]
    fn providers_are_recognised_from_the_issuer() {
        assert_eq!(detected(GITHUB_ACTIONS_ISSUER), Some("github"));
        assert_eq!(detected("https://gitlab.com/"), Some("gitlab"));
        assert_eq!(
            detected(&format!("https://login.microsoftonline.com/{TENANT}/v2.0")),
            Some("entra")
        );
        assert_eq!(
            detected(&format!("https://sts.windows.net/{TENANT}/")),
            Some("entra")
        );
        assert_eq!(
            detected("https://acme.okta.com/oauth2/default"),
            Some("okta")
        );
        assert_eq!(
            detected("https://acme.oktapreview.com/oauth2/aus1"),
            Some("okta")
        );
        assert_eq!(detected("https://accounts.google.com"), Some("google"));
        assert_eq!(
            detected(
                "https://sts.googleapis.com/v1/organizations/123456789012/locations/global/workloadIdentityPools/agents.global.org-123456789012.system.id.goog"
            ),
            Some("google-agent")
        );
        assert_eq!(
            detected("https://abc123-def456.tokens.sts.global.api.aws"),
            Some("aws")
        );
        // Look-alikes and everything else are plain OIDC issuers.
        for other in [
            "https://gitlab.example.com",
            "https://okta.com.example.org/oauth2/default",
            "https://notokta.com/oauth2/default",
            "https://login.microsoftonline.com.example.org/x/v2.0",
            "https://accounts.google.com.example.org",
            "https://oidc.circleci.com/org/8c8a6f63",
            "not a url",
        ] {
            assert_eq!(detected(other), None, "{other}");
        }
    }

    #[test]
    fn every_provider_has_scoping_claims_and_a_unique_id() {
        for (i, p) in PROVIDERS.iter().enumerate() {
            assert!(!p.scoping_claims.is_empty(), "{}", p.id);
            assert!(PROVIDERS[..i].iter().all(|q| q.id != p.id), "{}", p.id);
            assert_eq!(by_id(p.id), Some(p));
            let view = p.view("https://docs.example.com/");
            assert!(
                view["docs"].as_str().is_some_and(|d| d
                    .starts_with("https://docs.example.com/start/")
                    && !d.contains(".md")),
                "{view}"
            );
        }
    }

    #[test]
    fn entra_issuers_name_a_tenant_id_and_a_version() {
        let v2 =
            entra_issuer(&format!("https://login.microsoftonline.com/{TENANT}/v2.0")).expect("v2");
        assert_eq!((v2.tenant.as_str(), v2.version), (TENANT, EntraVersion::V2));
        assert_eq!(
            v2.sibling().as_deref(),
            Some(format!("https://sts.windows.net/{TENANT}").as_str())
        );
        let v1 = entra_issuer(&format!("https://sts.windows.net/{TENANT}/")).expect("v1");
        assert_eq!(v1.version, EntraVersion::V1);
        assert_eq!(
            v1.sibling().as_deref(),
            Some(format!("https://login.microsoftonline.com/{TENANT}/v2.0").as_str())
        );
        for bad in [
            "https://login.microsoftonline.com/contoso.onmicrosoft.com/v2.0",
            "https://login.microsoftonline.com/common/v2.0",
            "https://login.microsoftonline.com/organizations/v2.0",
        ] {
            let why = entra_issuer(bad).expect_err(bad);
            assert!(why.contains("tenant ID"), "{why}");
        }
        for bad in [
            format!("https://login.microsoftonline.com/{TENANT}"),
            format!("https://login.microsoftonline.com/{TENANT}/oauth2/v2.0/token"),
            format!("https://sts.windows.net/{TENANT}/v2.0"),
        ] {
            let why = entra_issuer(&bad).expect_err(&bad);
            assert!(why.contains("is neither"), "{why}");
        }
    }

    #[test]
    fn an_entra_trust_pins_one_identity_and_names_a_real_audience() {
        let entra = by_id("entra").expect("entra");
        let issuer = format!("https://login.microsoftonline.com/{TENANT}/v2.0");
        let api = "11111111-2222-3333-4444-555555555555";
        assert!(
            problems(
                entra,
                &issuer,
                api,
                OURS,
                &conditions(&[("oid", "aaaaaaaa-0000-0000-0000-000000000000")])
            )
            .is_empty()
        );
        // The tenant alone would let every application and agent of the tenant in.
        let found = problems(entra, &issuer, api, OURS, &conditions(&[("tid", TENANT)]));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "conditions");
        assert!(
            found[0].1.contains("oid, sub, azp, appid"),
            "{}",
            found[0].1
        );
        // Our own URL is the default audience, and Entra never signs a token for it.
        let found = problems(
            entra,
            &issuer,
            OURS,
            OURS,
            &conditions(&[("oid", "aaaaaaaa-0000-0000-0000-000000000000")]),
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "audience");
        assert!(found[0].1.contains("client ID"), "{}", found[0].1);
    }

    #[test]
    fn okta_needs_a_custom_authorization_server_and_a_client() {
        let okta = by_id("okta").expect("okta");
        let cid = conditions(&[("cid", "0oa1abcd")]);
        assert!(
            problems(
                okta,
                "https://acme.okta.com/oauth2/default",
                OURS,
                OURS,
                &cid
            )
            .is_empty()
        );
        assert!(
            problems(
                okta,
                "https://acme.okta.com/oauth2/aus9o8wzkhckw9TLa0h7",
                "api://silicon",
                OURS,
                &cid
            )
            .is_empty()
        );
        let found = problems(okta, "https://acme.okta.com", OURS, OURS, &cid);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "issuer");
        assert!(
            found[0].1.contains("https://acme.okta.com/oauth2/default"),
            "{}",
            found[0].1
        );
        let found = problems(
            okta,
            "https://acme.okta.com/oauth2/default",
            OURS,
            OURS,
            &conditions(&[("scp", "silicon")]),
        );
        assert_eq!(found[0].0, "conditions");
        assert!(found[0].1.contains("cid, sub"), "{}", found[0].1);
    }

    #[test]
    fn shared_issuers_must_pin_an_identity() {
        let pinned = conditions(&[("sub", "x")]);
        let loose = conditions(&[("azp", "x")]);
        for id in ["google", "google-agent", "aws"] {
            let p = by_id(id).expect(id);
            assert!(problems(p, p.issuer_format, OURS, OURS, &pinned).is_empty());
            let found = problems(p, p.issuer_format, OURS, OURS, &loose);
            assert_eq!(found.len(), 1, "{id}");
            assert_eq!(found[0].0, "conditions", "{id}");
        }
        // A Google service account may be named by email too.
        let google = by_id("google").expect("google");
        assert!(
            problems(
                google,
                GOOGLE_ISSUER,
                OURS,
                OURS,
                &conditions(&[("email", "scout@acme.iam.gserviceaccount.com")])
            )
            .is_empty()
        );
        // The wording GitHub and GitLab trusts have always been refused with.
        let github = by_id("github").expect("github");
        assert_eq!(
            github.scoping_problem(),
            "every GitHub Actions job can get a token from this issuer, so one condition must name the repository, the project or their owner: one of sub, repository, repository_id, repository_owner, repository_owner_id, job_workflow_ref"
        );
    }

    #[test]
    fn a_token_of_the_other_entra_version_is_explained() {
        let v1 = format!("https://sts.windows.net/{TENANT}/");
        let v2 = format!("https://login.microsoftonline.com/{TENANT}/v2.0");
        let (message, hint) =
            entra_version_mismatch(&v1, std::slice::from_ref(&v2)).expect("v1 token");
        assert!(
            message.contains("v1.0") && message.contains("v2.0"),
            "{message}"
        );
        assert!(hint.contains("requestedAccessTokenVersion"), "{hint}");
        assert!(hint.contains("--entra-v1"), "{hint}");
        let (message, hint) =
            entra_version_mismatch(&v2, std::slice::from_ref(&v1)).expect("v2 token");
        assert!(message.starts_with("this is a v2.0"), "{message}");
        assert!(hint.contains("--entra <tenant id>"), "{hint}");
        // Another tenant, or no Entra trust at all, is an ordinary missing trust.
        let other = "https://login.microsoftonline.com/11111111-1111-1111-1111-111111111111/v2.0";
        assert!(entra_version_mismatch(&v1, &[other.to_string()]).is_none());
        assert!(entra_version_mismatch(&v1, &[]).is_none());
        assert!(entra_version_mismatch("https://ci.example.com", &[v2]).is_none());
    }
}
