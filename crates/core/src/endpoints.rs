//! Every teamofsilicons.com address this service uses, in one place.
//!
//! Pages live on `<app>.teamofsilicons.com`, backends on `backend.<app>.teamofsilicons.com`. These
//! are only the defaults: each one has a setting (`SILICON_<APP>_URL` for pages,
//! `SILICON_<APP>_BACKEND_URL` for a backend; see `.env.example`), so a company can run its own.

/// The account site: the pages people open, and the token issuer (`iss`). Setting:
/// `ACCOUNTS_PUBLIC_URL`, which production must set.
pub const ACCOUNTS_SITE: &str = "https://accounts.teamofsilicons.com";

/// This service. Setting: `SILICON_ACCOUNTS_BACKEND_URL`, which production must set.
pub const ACCOUNTS_BACKEND: &str = "https://backend.accounts.teamofsilicons.com";

/// The developer site (pages). Setting: `SILICON_DEVELOPERS_URL`.
pub const DEVELOPERS_SITE: &str = "https://developers.teamofsilicons.com";

/// The published docs (pages). Setting: `ACCOUNTS_DOCS_URL`.
pub const DOCS_SITE: &str = "https://developers.teamofsilicons.com/docs/accounts";

/// Silicon Apps (pages): where people get apps. Setting: `SILICON_APPS_URL`.
pub const APPS_SITE: &str = "https://apps.teamofsilicons.com";

/// Silicon Organizations (pages): where people run their orgs. Setting: `SILICON_ORGANIZATIONS_URL`.
pub const ORGANIZATIONS_SITE: &str = "https://organizations.teamofsilicons.com";

/// Silicon Organizations' backend: who may manage an org's app. Setting:
/// `SILICON_ORGANIZATIONS_BACKEND_URL`.
pub const ORGANIZATIONS_BACKEND: &str = "https://backend.organizations.teamofsilicons.com";

/// Silicon Ting's backend: notifications to Silicons. Setting: `SILICON_TING_BACKEND_URL`.
pub const TING_BACKEND: &str = "https://backend.ting.teamofsilicons.com";

/// Silicon Interfaces' backend, which stores interfaces' logos and sign-in backgrounds. Setting:
/// `SILICON_INTERFACES_BACKEND_URL`.
pub const INTERFACES_BACKEND: &str = "https://backend.interfaces.teamofsilicons.com";

/// Where those files were before that backend had an address of its own. Saved links to it stay as
/// they are and are shown with the new address.
pub const OLD_INTERFACES_BACKEND: &str = "https://api.interfaces.teamofsilicons.com";

/// Iris, which draws default profile photos. Setting: `ACCOUNTS_IRIS_BASE_URL`. Accounts and other
/// apps save these links, so this address stays as it is.
pub const IRIS: &str = "https://iris.teamofsilicons.com";

/// Team of Silicons itself.
pub const COMPANY_SITE: &str = "https://teamofsilicons.com";
