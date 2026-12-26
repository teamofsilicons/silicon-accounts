//! Client metadata: IP, user agent, IP-derived timezone and Origin.

use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, FromRef, FromRequestParts};
use axum::http::HeaderMap;
use axum::http::request::Parts;
use secrecy::ExposeSecret;

use crate::config::Settings;
use crate::state::AppState;

/// Sent by the account site's own server with every request it passes on for a visitor: the
/// visitor's address, and `ACCOUNTS_SITE_KEY` to prove the site sent it. Without the right key the
/// address is ignored, so nobody else can pick the address their limits and history go by.
pub const VISITOR_ADDRESS_HEADER: &str = "x-accounts-visitor-address";
pub const SITE_KEY_HEADER: &str = "x-accounts-site-key";

/// The visitor's address from the account site, when the request proves it came through it.
fn from_site(headers: &HeaderMap, settings: &Settings) -> Option<IpAddr> {
    let key = settings.site_key.as_ref()?.expose_secret().as_bytes();
    let sent = headers.get(SITE_KEY_HEADER)?.as_bytes();
    if !crate::crypto::constant_time_eq(&crate::crypto::sha256(sent), &crate::crypto::sha256(key)) {
        return None;
    }
    headers
        .get(VISITOR_ADDRESS_HEADER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Who is calling. `ip` is the visitor the account site names ([`VISITOR_ADDRESS_HEADER`], only with
/// the right [`SITE_KEY_HEADER`]). Otherwise it comes from the socket (serve with
/// `into_make_service_with_connect_info::<SocketAddr>()`), or from the right-most
/// `X-Forwarded-For` entry when ACCOUNTS_TRUST_FORWARDED_FOR is true (the address the load
/// balancer appended; earlier entries can be forged by the client).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientMeta {
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    /// First valid IANA timezone from ACCOUNTS_IP_TIMEZONE_HEADERS.
    pub ip_timezone: Option<String>,
    pub origin: Option<String>,
}

impl ClientMeta {
    /// Extracts metadata from request parts.
    pub fn from_parts(parts: &Parts, settings: &Settings) -> ClientMeta {
        let headers = &parts.headers;
        let forwarded = if settings.trust_forwarded_for {
            headers
                .get_all("x-forwarded-for")
                .iter()
                .filter_map(|v| v.to_str().ok())
                .flat_map(|v| v.split(','))
                .map(str::trim)
                .rfind(|v| !v.is_empty())
                .and_then(|v| v.parse::<IpAddr>().ok())
                .map(|ip| ip.to_string())
        } else {
            None
        };
        let socket = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.ip().to_string());
        let ip_timezone = settings.ip_timezone_headers.iter().find_map(|h| {
            headers
                .get(h.as_str())
                .and_then(|v| v.to_str().ok())
                .and_then(|v| crate::normalize::normalize_timezone(v).ok())
        });
        ClientMeta {
            ip: from_site(headers, settings)
                .map(|ip| ip.to_string())
                .or(forwarded)
                .or(socket),
            user_agent: headers
                .get(axum::http::header::USER_AGENT)
                .and_then(|v| v.to_str().ok())
                .map(|v| v.chars().take(400).collect()),
            ip_timezone,
            origin: headers
                .get(axum::http::header::ORIGIN)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string),
        }
    }

    /// The IP or `"unknown"` (for rate-limit buckets).
    pub fn ip_or_unknown(&self) -> &str {
        self.ip.as_deref().unwrap_or("unknown")
    }
}

impl<S> FromRequestParts<S> for ClientMeta
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let state = AppState::from_ref(state);
        Ok(ClientMeta::from_parts(parts, &state.settings))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Request;

    fn parts(headers: &[(&str, &str)]) -> Parts {
        let mut b = Request::builder().uri("/x");
        for (k, v) in headers {
            b = b.header(*k, *v);
        }
        let (mut p, _) = b.body(()).expect("request").into_parts();
        p.extensions
            .insert(ConnectInfo(SocketAddr::from(([10, 0, 0, 9], 4000))));
        p
    }

    #[test]
    fn ip_from_socket_unless_forwarding_is_trusted() {
        let mut s = Settings::for_tests();
        let p = parts(&[
            ("x-forwarded-for", "6.6.6.6, 203.0.113.7"),
            ("user-agent", "curl/8"),
        ]);
        let m = ClientMeta::from_parts(&p, &s);
        assert_eq!(m.ip.as_deref(), Some("10.0.0.9"));
        assert_eq!(m.user_agent.as_deref(), Some("curl/8"));
        s.trust_forwarded_for = true;
        assert_eq!(
            ClientMeta::from_parts(&p, &s).ip.as_deref(),
            Some("203.0.113.7")
        );
    }

    #[test]
    fn the_visitor_address_needs_the_site_key() {
        let key = "test-site-key-0123456789abcdefghijkl";
        let mut s = Settings::for_tests();
        s.trust_forwarded_for = true;
        let ip = |s: &Settings, headers: &[(&str, &str)]| {
            ClientMeta::from_parts(&parts(headers), s)
                .ip
                .unwrap_or_default()
        };
        let forwarded = ("x-forwarded-for", "198.51.100.4");
        let visitor = (VISITOR_ADDRESS_HEADER, "203.0.113.7");
        // Not configured: nobody can name a visitor, not even with an empty key.
        assert_eq!(
            ip(&s, &[forwarded, visitor, (SITE_KEY_HEADER, "")]),
            "198.51.100.4"
        );
        s.site_key = Some(key.to_string().into());
        assert_eq!(ip(&s, &[forwarded, visitor]), "198.51.100.4", "no key");
        assert_eq!(
            ip(&s, &[forwarded, visitor, (SITE_KEY_HEADER, "wrong")]),
            "198.51.100.4"
        );
        assert_eq!(
            ip(&s, &[forwarded, visitor, (SITE_KEY_HEADER, key)]),
            "203.0.113.7"
        );
        assert_eq!(
            ip(
                &s,
                &[
                    forwarded,
                    (VISITOR_ADDRESS_HEADER, "2001:db8::7"),
                    (SITE_KEY_HEADER, key)
                ]
            ),
            "2001:db8::7"
        );
        // The site didn't say, or said something that isn't an address: the site's own address.
        assert_eq!(ip(&s, &[forwarded, (SITE_KEY_HEADER, key)]), "198.51.100.4");
        assert_eq!(
            ip(
                &s,
                &[
                    forwarded,
                    (VISITOR_ADDRESS_HEADER, "not an address"),
                    (SITE_KEY_HEADER, key)
                ]
            ),
            "198.51.100.4"
        );
    }

    #[test]
    fn timezone_from_headers() {
        let s = Settings::for_tests();
        let p = parts(&[
            ("cloudfront-viewer-time-zone", "Mars/Base"),
            ("x-vercel-ip-timezone", "asia/kolkata"),
        ]);
        assert_eq!(
            ClientMeta::from_parts(&p, &s).ip_timezone.as_deref(),
            Some("Asia/Kolkata")
        );
    }
}
