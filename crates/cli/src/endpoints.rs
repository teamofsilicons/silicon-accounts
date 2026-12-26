//! Every teamofsilicons.com address this CLI calls or prints, in one place.
//!
//! It calls one: the Silicon Accounts backend. `--accounts-backend-url`,
//! `SILICON_ACCOUNTS_BACKEND_URL` or `silicon-accounts config set accounts-backend-url` change it,
//! and the token issuer and the pages people open are read from that backend.

/// The Silicon Accounts backend, unless another one is set.
pub use silicon_accounts_client::DEFAULT_BASE_URL as ACCOUNTS_BACKEND;

/// The account site, for people. CLI 0.8 and older also called it, so their files name it.
pub const ACCOUNTS_SITE: &str = "https://accounts.teamofsilicons.com";

/// The developer site, where an app's sign-in is set up.
pub const DEVELOPERS_SITE: &str = "https://developers.teamofsilicons.com";

/// The published docs.
pub const DOCS_SITE: &str = "https://developers.teamofsilicons.com/docs/accounts";

/// Silicon Apps, where apps are created.
pub const APPS_SITE: &str = "https://apps.teamofsilicons.com";
