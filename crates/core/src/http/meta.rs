//! Client metadata: IP, user agent, IP-derived timezone and Origin.

use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, FromRef, FromRequestParts};
use axum::http::HeaderMap;
use axum::http::request::Parts;
use ipnet::IpNet;
use secrecy::ExposeSecret;

use crate::config::Settings;
use crate::repo::rate_limit;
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

/// An `X-Forwarded-For` entry: an address, maybe with a port, IPv4 also when it is written as IPv6.
fn forwarded_address(entry: &str) -> Option<IpAddr> {
    let entry = entry.trim();
    entry
        .parse::<IpAddr>()
        .ok()
        .or_else(|| entry.parse::<SocketAddr>().ok().map(|a| a.ip()))
        .or_else(|| entry.strip_prefix('[')?.strip_suffix(']')?.parse().ok())
        .map(|ip| ip.to_canonical())
}

/// The visitor's address behind a load balancer in `trusted`: the last address in
/// `X-Forwarded-For` that isn't one of ours. Everything before it may be made up by the visitor.
/// The connection's own address counts when it isn't the load balancer's. `None` when the load
/// balancer names nobody: its own address stands for everybody, so it is never taken for a visitor.
fn behind_proxy(headers: &HeaderMap, socket: IpAddr, trusted: &[IpNet]) -> Option<IpAddr> {
    let socket = socket.to_canonical();
    let ours = |ip: IpAddr| trusted.iter().any(|network| network.contains(&ip));
    if !ours(socket) {
        return Some(socket);
    }
    let lines: Vec<_> = headers.get_all("x-forwarded-for").iter().collect();
    for line in lines.into_iter().rev() {
        for entry in line.to_str().unwrap_or("").rsplit(',') {
            match forwarded_address(entry) {
                Some(ip) if ours(ip) => {}
                other => return other,
            }
        }
    }
    None
}

/// Who is calling. `ip` is the visitor the account site names ([`VISITOR_ADDRESS_HEADER`], only with
/// the right [`SITE_KEY_HEADER`]). Otherwise, with TRUSTED_PROXY_NETWORKS, it is what the load
/// balancer in those networks says ([`behind_proxy`]). Without it, it comes from the socket (serve
/// with `into_make_service_with_connect_info::<SocketAddr>()`), or from the right-most
/// `X-Forwarded-For` entry when ACCOUNTS_TRUST_FORWARDED_FOR is true (the address the proxy
/// appended; earlier entries can be forged by the client).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientMeta {
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    /// First valid IANA timezone from ACCOUNTS_IP_TIMEZONE_HEADERS.
    pub ip_timezone: Option<String>,
    pub origin: Option<String>,
    /// The request came from the load balancer, which didn't say for whom. `ip` is `None`, and the
    /// limits per address leave the request alone: limiting the load balancer would lock everybody out.
    pub behind_proxy_unnamed: bool,
}

impl ClientMeta {
    /// Extracts metadata from request parts.
    pub fn from_parts(parts: &Parts, settings: &Settings) -> ClientMeta {
        let headers = &parts.headers;
        let socket = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.ip());
        let mut behind_proxy_unnamed = false;
        let forwarded = if let Some(trusted) = &settings.trusted_proxy_networks {
            let ip = socket.and_then(|ip| behind_proxy(headers, ip, trusted));
            behind_proxy_unnamed = socket.is_some() && ip.is_none();
            ip.map(|ip| ip.to_string())
        } else if settings.trust_forwarded_for {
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
        let ip_timezone = settings.ip_timezone_headers.iter().find_map(|h| {
            headers
                .get(h.as_str())
                .and_then(|v| v.to_str().ok())
                .and_then(|v| crate::normalize::normalize_timezone(v).ok())
        });
        let named = from_site(headers, settings).map(|ip| ip.to_string());
        behind_proxy_unnamed &= named.is_none();
        let own = socket.filter(|_| !behind_proxy_unnamed);
        ClientMeta {
            ip: named.or(forwarded).or(own.map(|ip| ip.to_string())),
            behind_proxy_unnamed,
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

    /// The IP or `"unknown"` (for rate-limit buckets), or [`rate_limit::NOBODY`], which is never
    /// limited, when only the load balancer's own address is known.
    pub fn ip_or_unknown(&self) -> &str {
        match self.ip.as_deref() {
            Some(ip) => ip,
            None if self.behind_proxy_unnamed => rate_limit::NOBODY,
            None => "unknown",
        }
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

    /// The address of a request from `socket` with these `X-Forwarded-For` lines, behind a load
    /// balancer in 10.0.0.0/16 or fd00::/8.
    fn behind(socket: &str, lines: &[&str]) -> String {
        meta_behind(socket, lines).ip.expect("an address")
    }

    fn meta_behind(socket: &str, lines: &[&str]) -> ClientMeta {
        let mut s = Settings::for_tests();
        s.trusted_proxy_networks = Some(vec![
            "10.0.0.0/16".parse().expect("network"),
            "fd00::/8".parse().expect("network"),
        ]);
        // Ignored now: the networks decide.
        s.trust_forwarded_for = true;
        let headers: Vec<_> = lines.iter().map(|l| ("x-forwarded-for", *l)).collect();
        let mut p = parts(&headers);
        p.extensions.insert(ConnectInfo(SocketAddr::new(
            socket.parse().expect("address"),
            4000,
        )));
        ClientMeta::from_parts(&p, &s)
    }

    #[test]
    fn only_the_load_balancer_names_the_visitor() {
        let lb = "10.0.0.9";
        assert_eq!(behind(lb, &["203.0.113.7"]), "203.0.113.7");
        // The visitor wrote the first entries, the load balancer the last one.
        assert_eq!(behind(lb, &["6.6.6.6, 203.0.113.7"]), "203.0.113.7");
        assert_eq!(behind(lb, &["6.6.6.6", "203.0.113.7"]), "203.0.113.7");
        assert_eq!(
            behind(lb, &["10.0.0.1, 6.6.6.6", "203.0.113.7, 10.0.4.4"]),
            "203.0.113.7",
            "an address of ours at the end is another proxy of ours"
        );
        // Not from the load balancer: what the header says doesn't count.
        assert_eq!(behind("198.51.100.4", &["203.0.113.7"]), "198.51.100.4");
        assert_eq!(behind("10.1.0.9", &["203.0.113.7"]), "10.1.0.9");
        assert!(!meta_behind(lb, &["203.0.113.7"]).behind_proxy_unnamed);
        assert!(!meta_behind("10.1.0.9", &[]).behind_proxy_unnamed);
    }

    #[test]
    fn the_load_balancer_itself_is_never_a_visitor() {
        // Nothing but our own addresses, nothing at all, or something that isn't an address:
        // whatever stands before that can't be believed.
        for lines in [
            &["10.0.0.1, 10.0.0.2"][..],
            &[],
            &["203.0.113.7, unknown"],
            &["203.0.113.7,"],
            &[""],
            &["203.0.113.7, 1.2.3"],
        ] {
            let meta = meta_behind("10.0.0.9", lines);
            assert_eq!(meta.ip, None, "{lines:?}");
            assert_eq!(meta.ip_or_unknown(), rate_limit::NOBODY, "{lines:?}");
        }
    }

    #[test]
    fn addresses_behind_the_load_balancer_come_in_every_notation() {
        for (entry, ip) in [
            ("203.0.113.7:51234", "203.0.113.7"),
            ("::ffff:203.0.113.7", "203.0.113.7"),
            ("[::ffff:203.0.113.7]:443", "203.0.113.7"),
            ("2001:db8::7", "2001:db8::7"),
            ("[2001:db8::7]", "2001:db8::7"),
            ("[2001:db8::7]:443", "2001:db8::7"),
            ("203.0.113.7, ::ffff:10.0.0.3", "203.0.113.7"),
            ("203.0.113.7, 10.0.0.3:80, fd00::3", "203.0.113.7"),
        ] {
            assert_eq!(behind("::ffff:10.0.0.9", &[entry]), ip, "{entry}");
            assert_eq!(behind("fd00::9", &[entry]), ip, "{entry}");
        }
        assert_eq!(behind("::ffff:198.51.100.4", &["6.6.6.6"]), "198.51.100.4");
    }

    #[test]
    fn the_site_key_goes_first_behind_the_load_balancer_too() {
        let key = "test-site-key-0123456789abcdefghijkl";
        let mut s = Settings::for_tests();
        s.site_key = Some(key.to_string().into());
        s.trusted_proxy_networks = Some(vec!["10.0.0.0/16".parse().expect("network")]);
        let ip = |sent: &str| {
            let p = parts(&[
                ("x-forwarded-for", "198.51.100.4"),
                (VISITOR_ADDRESS_HEADER, "203.0.113.7"),
                (SITE_KEY_HEADER, sent),
            ]);
            ClientMeta::from_parts(&p, &s).ip.expect("an address")
        };
        assert_eq!(ip(key), "203.0.113.7");
        assert_eq!(ip("wrong"), "198.51.100.4");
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
