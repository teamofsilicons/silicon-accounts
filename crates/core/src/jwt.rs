//! JWTs signed with Ed25519 (EdDSA): access tokens, OIDC id_tokens and the JWKS.
//!
//! Access token claims (`AccessClaims`): `iss` (public URL), `sub` (account uuid), `aud` (app_id),
//! `exp`, `iat`, `nbf`, `jti`, `kind`, `id` (c:/si: id at issue time), `mid` (membership id),
//! `fid` (token family uuid), `scope` (space separated). Header carries `kid`, and `seal` on an
//! access token.
//!
//! **The seal.** A quantum computer could work out an Ed25519 private key from the public key we
//! publish, and sign tokens with it. So an access token also carries an HMAC-SHA256 of its claims,
//! made with a secret that never leaves the service (derived from the token pepper) and that such a
//! machine doesn't break. Accounts accepts no access token without a good seal. Apps ignore it: they
//! check the signature, and Accounts' answer about the token covers the seal. A post-quantum
//! signature (ML-DSA, RFC 9964) would do the same at five to eight times the size, on every request.

use std::collections::BTreeMap;
use std::fmt;

use ed25519_dalek::SigningKey;
use ed25519_dalek::pkcs8::{DecodePrivateKey, EncodePrivateKey};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::crypto::{b64url, b64url_decode, constant_time_eq, hmac_sha256};
use crate::models::AccountKind;

/// The header field with an access token's seal.
const SEAL: &str = "seal";

/// JWT failures with precise, caller-facing descriptions.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JwtError {
    #[error("the token is not a well-formed JWT ({0})")]
    Malformed(String),
    #[error("the token's signature does not verify against Silicon Accounts' signing key")]
    BadSignature,
    #[error("the token was signed with key id '{0}', which Silicon Accounts does not use")]
    UnknownKey(String),
    #[error("the token expired")]
    Expired,
    #[error("the token is not valid yet (nbf is in the future)")]
    NotYetValid,
    #[error("the token was issued by '{got}', not by {expected}")]
    WrongIssuer { expected: String, got: String },
    #[error("the token was issued to app '{got}', not to '{expected}'")]
    WrongAudience { expected: String, got: String },
    #[error("could not sign the token: {0}")]
    Sign(String),
    #[error("invalid signing key: {0}")]
    Key(String),
}

/// Parses ACCOUNTS_JWT_PRIVATE_KEY: an Ed25519 PKCS#8 PEM (literal `\n` escapes allowed) or a
/// base64url 32-byte seed.
pub fn parse_private_key(value: &str) -> Result<SigningKey, String> {
    let v = value.trim();
    if v.contains("BEGIN") {
        let pem = v.replace("\\n", "\n");
        return SigningKey::from_pkcs8_pem(&pem).map_err(|e| {
            format!("is not an Ed25519 PKCS#8 PEM private key ({e}); generate one with `openssl genpkey -algorithm ed25519`")
        });
    }
    let seed = crate::config::decode_key32(v).map_err(|e| {
        format!("{e} (expected an Ed25519 PKCS#8 PEM, or a base64url 32-byte seed)")
    })?;
    Ok(SigningKey::from_bytes(&seed))
}

/// Parses ACCOUNTS_JWT_PUBLIC_KEYS: a JSON object of key ids and base64url 32-byte Ed25519 public keys.
pub fn parse_public_keys(value: &str) -> Result<BTreeMap<String, [u8; 32]>, String> {
    let keys: BTreeMap<String, String> = serde_json::from_str(value)
        .map_err(|e| format!("is not a JSON object of key ids and base64url public keys ({e})"))?;
    keys.into_iter()
        .map(|(kid, key)| {
            check_key_id(&kid).map_err(|e| format!("has the key id '{kid}', which {e}"))?;
            let bytes = crate::config::decode_key32(&key)
                .map_err(|e| format!("has a key '{kid}' that is no Ed25519 public key: {e}"))?;
            ed25519_dalek::VerifyingKey::from_bytes(&bytes)
                .ok()
                .filter(|key| !key.is_weak())
                .ok_or_else(|| format!("has a key '{kid}' that is no Ed25519 public key"))?;
            Ok((kid, bytes))
        })
        .collect()
}

/// A key id is short and plain: it goes into every token's header.
pub fn check_key_id(kid: &str) -> Result<(), &'static str> {
    if (1..=64).contains(&kid.len())
        && kid
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    {
        Ok(())
    } else {
        Err("must be 1-64 characters of A-Z, a-z, 0-9, '-', '_' or '.'")
    }
}

/// Ed25519 PKCS#8 PEM for a seed (dev tooling).
pub fn private_key_pem(seed: &[u8; 32]) -> Result<String, JwtError> {
    let key = SigningKey::from_bytes(seed);
    key.to_pkcs8_pem(Default::default())
        .map(|p| p.to_string())
        .map_err(|e| JwtError::Key(e.to_string()))
}

/// Claims of an access token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessClaims {
    pub iss: String,
    /// Account uuid.
    pub sub: String,
    /// app_id (`silicon-accounts` for first-party tokens).
    pub aud: String,
    pub exp: i64,
    pub iat: i64,
    pub nbf: i64,
    pub jti: String,
    pub kind: AccountKind,
    /// `c:` / `si:` id at issue time.
    pub id: String,
    /// Membership id `{app_id}:{uuid}`.
    pub mid: String,
    /// Token family uuid.
    pub fid: String,
    /// Space-separated scopes.
    pub scope: String,
}

impl AccessClaims {
    /// Family id as a UUID.
    pub fn family_id(&self) -> Option<uuid::Uuid> {
        uuid::Uuid::parse_str(&self.fid).ok()
    }

    /// Granted scopes.
    pub fn scopes(&self) -> Vec<crate::models::Scope> {
        crate::models::Scope::parse_list_lenient(&self.scope)
    }
}

/// What to put in an access token (issuer, times and jti are filled in by the signer).
#[derive(Debug, Clone)]
pub struct AccessTokenInput<'a> {
    pub account_uuid: &'a str,
    pub app_id: &'a str,
    pub kind: AccountKind,
    pub id: &'a str,
    pub family_id: uuid::Uuid,
    pub scope: &'a str,
    pub ttl_seconds: i64,
}

/// OIDC id_token claims. Contact claims are present only when their scope was granted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdTokenClaims {
    pub iss: String,
    pub sub: String,
    pub aud: String,
    pub exp: i64,
    pub iat: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_time: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nonce: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preferred_username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email_verified: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone_number_verified: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoneinfo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub birthdate: Option<String>,
    /// Beside `birthdate`: whether somebody gave it. False = it is made up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dob_given: Option<bool>,
}

/// The service's signing key, its id and its issuer, and the public keys that count besides it.
#[derive(Clone)]
pub struct JwtKeys {
    kid: String,
    issuer: String,
    encoding: EncodingKey,
    /// The signing key's own public key first, then the others.
    public_keys: Vec<PublicKey>,
    /// The secret that access tokens are sealed with (see the module comment).
    seal_key: Zeroizing<[u8; 32]>,
}

/// A key that tokens are checked with: published in the JWKS and accepted here.
#[derive(Clone)]
struct PublicKey {
    kid: String,
    bytes: [u8; 32],
    decoding: DecodingKey,
}

impl PublicKey {
    fn new(kid: &str, bytes: [u8; 32]) -> PublicKey {
        PublicKey {
            kid: kid.to_string(),
            decoding: DecodingKey::from_ed_der(&bytes),
            bytes,
        }
    }

    /// The key as a JWK (`kty OKP`, `crv Ed25519`).
    fn jwk(&self) -> Value {
        json!({
            "kty": "OKP",
            "crv": "Ed25519",
            "x": b64url(&self.bytes),
            "kid": self.kid,
            "use": "sig",
            "alg": "EdDSA",
        })
    }
}

impl fmt::Debug for JwtKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JwtKeys")
            .field("kid", &self.kid)
            .field("issuer", &self.issuer)
            .finish_non_exhaustive()
    }
}

impl JwtKeys {
    /// Builds the keys from a signing key.
    pub fn new(
        signing: &SigningKey,
        kid: &str,
        issuer: &str,
        seal_key: [u8; 32],
    ) -> Result<JwtKeys, JwtError> {
        let der = signing
            .to_pkcs8_der()
            .map_err(|e| JwtError::Key(e.to_string()))?;
        Ok(JwtKeys {
            kid: kid.to_string(),
            issuer: issuer.to_string(),
            encoding: EncodingKey::from_ed_der(der.as_bytes()),
            public_keys: vec![PublicKey::new(kid, signing.verifying_key().to_bytes())],
            seal_key: Zeroizing::new(seal_key),
        })
    }

    /// Also publishes and accepts these keys (ACCOUNTS_JWT_PUBLIC_KEYS), so the signing key can be
    /// changed while tokens of the one before it are still in use.
    #[must_use]
    pub fn with_public_keys(mut self, others: &BTreeMap<String, [u8; 32]>) -> JwtKeys {
        for (kid, bytes) in others {
            if kid != &self.kid {
                self.public_keys.push(PublicKey::new(kid, *bytes));
            }
        }
        self
    }

    /// Parses ACCOUNTS_JWT_PRIVATE_KEY (PEM or seed).
    pub fn from_private_key(
        value: &str,
        kid: &str,
        issuer: &str,
        seal_key: [u8; 32],
    ) -> Result<JwtKeys, JwtError> {
        let key = parse_private_key(value).map_err(JwtError::Key)?;
        JwtKeys::new(&key, kid, issuer, seal_key)
    }

    /// A fresh random key (tests and dev tooling). Returns the keys and the base64url seed.
    pub fn generate(kid: &str, issuer: &str) -> Result<(JwtKeys, String), JwtError> {
        let seed = crate::crypto::random_bytes::<32>();
        let key = SigningKey::from_bytes(&seed);
        let seal_key = crate::crypto::random_bytes::<32>();
        Ok((JwtKeys::new(&key, kid, issuer, seal_key)?, b64url(&seed)))
    }

    pub fn kid(&self) -> &str {
        &self.kid
    }

    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// The public keys as JWKs, the signing key's own first.
    pub fn jwks(&self) -> Vec<Value> {
        self.public_keys.iter().map(PublicKey::jwk).collect()
    }

    /// The key to check a token with: the one its header names, or the signing key's own when it names
    /// none. Refuses any other algorithm and any other key.
    fn key_for(&self, token: &str) -> Result<&DecodingKey, JwtError> {
        let header =
            jsonwebtoken::decode_header(token).map_err(|e| JwtError::Malformed(e.to_string()))?;
        if header.alg != Algorithm::EdDSA {
            return Err(JwtError::Malformed(format!(
                "alg is {:?}, expected EdDSA",
                header.alg
            )));
        }
        let kid = header.kid.unwrap_or_else(|| self.kid.clone());
        match self.public_keys.iter().find(|k| k.kid == kid) {
            Some(key) => Ok(&key.decoding),
            None => Err(JwtError::UnknownKey(kid)),
        }
    }

    /// Signs any claims with the `kid` header.
    pub fn sign<T: Serialize>(&self, claims: &T) -> Result<String, JwtError> {
        jsonwebtoken::encode(&self.header(), claims, &self.encoding)
            .map_err(|e| JwtError::Sign(e.to_string()))
    }

    fn header(&self) -> Header {
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        header
    }

    /// The seal of a token's claims, as they stand in the token (base64url).
    fn seal(&self, claims: &str) -> [u8; 32] {
        hmac_sha256(self.seal_key.as_slice(), claims.as_bytes())
    }

    /// Refuses an access token whose seal is missing or wrong, however good its signature is.
    fn check_seal(&self, token: &str) -> Result<(), JwtError> {
        let header =
            jsonwebtoken::decode_header(token).map_err(|e| JwtError::Malformed(e.to_string()))?;
        let given = header
            .extras
            .inner()
            .get(SEAL)
            .and_then(Value::as_str)
            .and_then(|seal| b64url_decode(seal).ok());
        let claims = token.split('.').nth(1).unwrap_or_default();
        match given {
            Some(given) if constant_time_eq(&given, &self.seal(claims)) => Ok(()),
            _ => Err(JwtError::BadSignature),
        }
    }

    /// Verifies signature, `kid`, `iss`, `exp` and `nbf` (30 s leeway), optionally `aud`, and
    /// returns the claims.
    pub fn verify<T: DeserializeOwned>(
        &self,
        token: &str,
        audience: Option<&str>,
    ) -> Result<T, JwtError> {
        let key = self.key_for(token)?;
        let mut validation = Validation::new(Algorithm::EdDSA);
        validation.leeway = 30;
        validation.validate_nbf = true;
        validation.validate_aud = false;
        validation.set_required_spec_claims(&["exp", "iss", "sub", "aud"]);
        let data = jsonwebtoken::decode::<Value>(token, key, &validation).map_err(map_jwt_error)?;
        let claims = data.claims;
        let iss = claims
            .get("iss")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if iss != self.issuer {
            return Err(JwtError::WrongIssuer {
                expected: self.issuer.clone(),
                got: iss.to_string(),
            });
        }
        // Identity tokens are for outside services only (they are RS256, so this can't be
        // reached today; it keeps holding if that ever changes).
        if claims.get("token_use").and_then(Value::as_str)
            == Some(crate::identity_tokens::TOKEN_USE_IDENTITY)
        {
            return Err(JwtError::Malformed(
                "it is an identity token (token_use=identity), which is never accepted here".into(),
            ));
        }
        if let Some(expected) = audience {
            let got = match claims.get("aud") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Array(a)) => a
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
                _ => String::new(),
            };
            if got != expected {
                return Err(JwtError::WrongAudience {
                    expected: expected.to_string(),
                    got,
                });
            }
        }
        serde_json::from_value(claims)
            .map_err(|e| JwtError::Malformed(format!("unexpected claims: {e}")))
    }

    /// Signs an access token; returns the JWT and its claims.
    pub fn sign_access(
        &self,
        input: &AccessTokenInput<'_>,
    ) -> Result<(String, AccessClaims), JwtError> {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let claims = AccessClaims {
            iss: self.issuer.clone(),
            sub: input.account_uuid.to_string(),
            aud: input.app_id.to_string(),
            exp: now + input.ttl_seconds,
            iat: now,
            nbf: now,
            jti: uuid::Uuid::now_v7().to_string(),
            kind: input.kind,
            id: input.id.to_string(),
            mid: crate::ids::membership_id(input.app_id, input.account_uuid),
            fid: input.family_id.to_string(),
            scope: input.scope.to_string(),
        };
        let body = serde_json::to_vec(&claims).map_err(|e| JwtError::Sign(e.to_string()))?;
        let mut header = self.header();
        header
            .extras
            .insert(SEAL, b64url(&self.seal(&b64url(&body))));
        let token = jsonwebtoken::encode(&header, &claims, &self.encoding)
            .map_err(|e| JwtError::Sign(e.to_string()))?;
        Ok((token, claims))
    }

    /// Verifies an access token (optionally for one audience).
    pub fn verify_access(
        &self,
        token: &str,
        audience: Option<&str>,
    ) -> Result<AccessClaims, JwtError> {
        let mut claims: AccessClaims = self.verify(token, None)?;
        self.check_seal(token)?;
        canonicalize_first_party_claims(&mut claims);
        if let Some(expected) = audience {
            let expected = crate::canonical_first_party_app_id(expected);
            if claims.aud != expected {
                return Err(JwtError::WrongAudience {
                    expected: expected.to_string(),
                    got: claims.aud,
                });
            }
        }
        Ok(claims)
    }

    /// Verifies an access token's signature, `kid` and issuer, but **not** its expiry, `nbf` or
    /// audience: for ending a sign-in with an access token that already expired (token
    /// revocation). Never use it to authorize a request.
    pub fn verify_access_ignoring_expiry(&self, token: &str) -> Result<AccessClaims, JwtError> {
        let key = self.key_for(token)?;
        let mut validation = Validation::new(Algorithm::EdDSA);
        validation.validate_exp = false;
        validation.validate_nbf = false;
        validation.validate_aud = false;
        validation.set_required_spec_claims(&["iss", "sub", "aud"]);
        let data = jsonwebtoken::decode::<Value>(token, key, &validation).map_err(map_jwt_error)?;
        self.check_seal(token)?;
        let claims = data.claims;
        let iss = claims
            .get("iss")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if iss != self.issuer {
            return Err(JwtError::WrongIssuer {
                expected: self.issuer.clone(),
                got: iss.to_string(),
            });
        }
        let mut claims: AccessClaims = serde_json::from_value(claims)
            .map_err(|e| JwtError::Malformed(format!("unexpected claims: {e}")))?;
        canonicalize_first_party_claims(&mut claims);
        Ok(claims)
    }

    /// Signs an id_token (the caller fills `iss`, `aud`, times and contact claims).
    pub fn sign_id_token(&self, claims: &IdTokenClaims) -> Result<String, JwtError> {
        self.sign(claims)
    }
}

// Called only after signature, issuer and relevant time checks have passed.
fn canonicalize_first_party_claims(claims: &mut AccessClaims) {
    if claims.aud == "accounts" {
        claims.aud = crate::FIRST_PARTY_APP_ID.to_string();
        claims.mid = crate::ids::membership_id(crate::FIRST_PARTY_APP_ID, &claims.sub);
    }
}

fn map_jwt_error(e: jsonwebtoken::errors::Error) -> JwtError {
    use jsonwebtoken::errors::ErrorKind;
    match e.kind() {
        ErrorKind::ExpiredSignature => JwtError::Expired,
        ErrorKind::ImmatureSignature => JwtError::NotYetValid,
        ErrorKind::InvalidSignature => JwtError::BadSignature,
        ErrorKind::MissingRequiredClaim(c) => JwtError::Malformed(format!("missing claim '{c}'")),
        other => JwtError::Malformed(format!("{other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{DEV_JWT_KEY_ID, DEV_JWT_SEED};

    fn keys() -> JwtKeys {
        JwtKeys::from_private_key(
            DEV_JWT_SEED,
            DEV_JWT_KEY_ID,
            "http://localhost:8590",
            [7; 32],
        )
        .expect("dev key")
    }

    fn input(family: uuid::Uuid) -> AccessTokenInput<'static> {
        AccessTokenInput {
            account_uuid: "a8K",
            app_id: "briefcase",
            kind: AccountKind::Carbon,
            id: "c:saket",
            family_id: family,
            scope: "profile email",
            ttl_seconds: 1800,
        }
    }

    #[test]
    fn access_token_round_trip() {
        let k = keys();
        let fid = uuid::Uuid::now_v7();
        let (jwt, claims) = k.sign_access(&input(fid)).expect("sign");
        let header = jsonwebtoken::decode_header(&jwt).expect("header");
        assert_eq!(header.kid.as_deref(), Some("dev-1"));
        assert_eq!(header.alg, Algorithm::EdDSA);
        let back = k.verify_access(&jwt, Some("briefcase")).expect("verify");
        assert_eq!(back, claims);
        assert_eq!(back.mid, "briefcase:a8K");
        assert_eq!(back.family_id(), Some(fid));
        assert_eq!(back.exp - back.iat, 1800);
        assert_eq!(
            k.verify_access(&jwt, Some("silicon-accounts")),
            Err(JwtError::WrongAudience {
                expected: "silicon-accounts".into(),
                got: "briefcase".into()
            })
        );
    }

    #[test]
    fn a_stolen_signing_key_alone_makes_no_access_token() {
        let k = keys();
        let (jwt, claims) = k.sign_access(&input(uuid::Uuid::now_v7())).expect("sign");
        let seal = jsonwebtoken::decode_header(&jwt).expect("header").extras;
        // Whoever has the signing key, but not the seal's secret, signs anything they like: without a
        // seal, with the seal of another secret, or with one taken from a real token.
        let thief = JwtKeys::from_private_key(
            DEV_JWT_SEED,
            DEV_JWT_KEY_ID,
            "http://localhost:8590",
            [8; 32],
        )
        .expect("same signing key");
        let mut other = claims.clone();
        other.sub = "somebody-else".into();
        let mut header = thief.header();
        header.extras = seal;
        for forged in [
            thief.sign(&claims).expect("sign"),
            thief
                .sign_access(&input(uuid::Uuid::now_v7()))
                .expect("sign")
                .0,
            jsonwebtoken::encode(&header, &other, &thief.encoding).expect("sign"),
        ] {
            assert!(
                k.verify::<Value>(&forged, None).is_ok(),
                "the signature is good"
            );
            assert_eq!(k.verify_access(&forged, None), Err(JwtError::BadSignature));
            assert_eq!(
                k.verify_access_ignoring_expiry(&forged),
                Err(JwtError::BadSignature)
            );
        }
        assert_eq!(k.verify_access(&jwt, None), Ok(claims));
        assert!(jwt.len() < 700, "{} characters", jwt.len());
    }

    #[test]
    fn rejects_foreign_expired_and_tampered_tokens() {
        let k = keys();
        let (other, _) = JwtKeys::generate("dev-1", "http://localhost:8590").expect("gen");
        let (jwt, _) = other
            .sign_access(&input(uuid::Uuid::now_v7()))
            .expect("sign");
        assert_eq!(k.verify_access(&jwt, None), Err(JwtError::BadSignature));

        // Changing the signing key keeps the seal's secret.
        let (_, seed) = JwtKeys::generate("old-key", "http://localhost:8590").expect("gen");
        let other_kid =
            JwtKeys::from_private_key(&seed, "old-key", "http://localhost:8590", [7; 32])
                .expect("key");
        let (jwt, _) = other_kid
            .sign_access(&input(uuid::Uuid::now_v7()))
            .expect("sign");
        assert_eq!(
            k.verify_access(&jwt, None),
            Err(JwtError::UnknownKey("old-key".into()))
        );

        // A key that counts besides the signing key makes its tokens good, and only its own.
        let both = k.clone().with_public_keys(&BTreeMap::from([(
            "old-key".to_string(),
            other_kid.public_keys[0].bytes,
        )]));
        assert!(both.verify_access(&jwt, None).is_ok());
        assert!(both.verify_access_ignoring_expiry(&jwt).is_ok());
        let (signed_now, _) = both
            .sign_access(&input(uuid::Uuid::now_v7()))
            .expect("sign");
        assert!(
            k.verify_access(&signed_now, None).is_ok(),
            "the old key signs nothing"
        );
        let (forged, _) = JwtKeys::generate("old-key", "http://localhost:8590").expect("gen");
        let (jwt, _) = forged
            .sign_access(&input(uuid::Uuid::now_v7()))
            .expect("sign");
        assert_eq!(both.verify_access(&jwt, None), Err(JwtError::BadSignature));
        let published: Vec<_> = both.jwks().iter().map(|k| k["kid"].clone()).collect();
        assert_eq!(published, ["dev-1", "old-key"]);

        let mut expired = input(uuid::Uuid::now_v7());
        expired.ttl_seconds = -120;
        let (jwt, claims) = k.sign_access(&expired).expect("sign");
        assert_eq!(k.verify_access(&jwt, None), Err(JwtError::Expired));
        // Revocation still recognizes an expired token of ours (signature, kid and issuer
        // checked), but nothing foreign.
        assert_eq!(k.verify_access_ignoring_expiry(&jwt), Ok(claims));
        let (foreign, _) = other
            .sign_access(&input(uuid::Uuid::now_v7()))
            .expect("sign");
        assert_eq!(
            k.verify_access_ignoring_expiry(&foreign),
            Err(JwtError::BadSignature)
        );

        let other_issuer =
            JwtKeys::from_private_key(DEV_JWT_SEED, DEV_JWT_KEY_ID, "https://evil.test", [7; 32])
                .expect("k");
        let (jwt, _) = other_issuer
            .sign_access(&input(uuid::Uuid::now_v7()))
            .expect("sign");
        assert!(matches!(
            k.verify_access(&jwt, None),
            Err(JwtError::WrongIssuer { .. })
        ));

        assert!(matches!(
            k.verify_access("not.a.jwt", None),
            Err(JwtError::Malformed(_))
        ));
    }

    #[test]
    fn jwks_matches_the_key() {
        let k = keys();
        let jwks = k.jwks();
        assert_eq!(jwks.len(), 1);
        let key = &jwks[0];
        assert_eq!(key["kty"], "OKP");
        assert_eq!(key["crv"], "Ed25519");
        assert_eq!(key["alg"], "EdDSA");
        assert_eq!(key["kid"], "dev-1");
        // A verifier built only from the JWKS accepts our tokens.
        let x = key["x"].as_str().expect("x");
        let decoding = DecodingKey::from_ed_components(x).expect("jwk");
        let (jwt, _) = k.sign_access(&input(uuid::Uuid::now_v7())).expect("sign");
        let mut v = Validation::new(Algorithm::EdDSA);
        v.set_audience(&["briefcase"]);
        let data =
            jsonwebtoken::decode::<AccessClaims>(&jwt, &decoding, &v).expect("verify with jwks");
        assert_eq!(data.claims.sub, "a8K");
    }

    #[test]
    fn pem_and_seed_keys_agree() {
        let seed = crate::config::decode_key32(DEV_JWT_SEED).expect("seed");
        let pem = private_key_pem(&seed).expect("pem");
        assert!(pem.contains("BEGIN PRIVATE KEY"));
        let from_pem = parse_private_key(&pem).expect("pem parses");
        let escaped = pem.replace('\n', "\\n");
        let from_escaped = parse_private_key(&escaped).expect("escaped pem parses");
        let from_seed = parse_private_key(DEV_JWT_SEED).expect("seed parses");
        assert_eq!(from_pem.to_bytes(), from_seed.to_bytes());
        assert_eq!(from_escaped.to_bytes(), from_seed.to_bytes());
        assert!(parse_private_key("nope").is_err());
    }

    #[test]
    fn id_token_omits_ungranted_claims() {
        let k = keys();
        let claims = IdTokenClaims {
            iss: k.issuer().into(),
            sub: "a8K".into(),
            aud: "quill-docs".into(),
            exp: time::OffsetDateTime::now_utc().unix_timestamp() + 600,
            iat: time::OffsetDateTime::now_utc().unix_timestamp(),
            nonce: Some("n-1".into()),
            name: Some("Saket".into()),
            ..Default::default()
        };
        let jwt = k.sign_id_token(&claims).expect("sign");
        let v: Value = k.verify(&jwt, Some("quill-docs")).expect("verify");
        assert_eq!(v["nonce"], "n-1");
        assert!(v.get("email").is_none());
    }
}
