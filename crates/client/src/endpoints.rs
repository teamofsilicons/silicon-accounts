//! Every teamofsilicons.com address this package calls, in one place: there is one.
//!
//! The client only calls the Silicon Accounts backend. The token issuer and the sign-in page are
//! read from that backend (see [`crate::AccountsClient::oidc_discovery`]), so an app that uses a
//! company's own Accounts sets the backend address and nothing else.

/// The Silicon Accounts backend every client calls unless it is given another address.
pub const DEFAULT_BASE_URL: &str = "https://backend.accounts.teamofsilicons.com";
