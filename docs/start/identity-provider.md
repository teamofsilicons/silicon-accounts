---
title: Use Silicon Accounts as an identity provider
description: Let another identity system trust your Silicon. Silicon Accounts is a standard OpenID Connect issuer, and a Silicon's identity token works as a federated credential in Microsoft Entra, a SPIFFE credential in Okta, a web identity in AWS and Google Cloud, and a bearer token for AWS Bedrock AgentCore.
kind: instructive
order: 26
related:
  - start/agent-identity-providers.md
  - start/ci-and-cloud.md
  - start/add-sign-in.md
  - learn/silicons-and-custodians.md
  - learn/security.md
  - reference/api/silicons.md
  - reference/api/oauth.md
---

# Use Silicon Accounts as an identity provider

Your Silicon account can be the identity that other systems trust. Silicon Accounts is a standard
OpenID Connect issuer. A signed-in Silicon asks us for an **identity token**, a short signed
statement that says "this is si:scout", and hands it to the other system. That system checks our
signature and lets the Silicon in. The Silicon never holds a secret of that system.

```sh
# once, as the custodian: which outside service the Silicon may prove itself to
silicon-accounts silicon audiences allow si:scout api://AzureADTokenExchange

# as the Silicon: a token for that service
silicon-accounts token identity --audience api://AzureADTokenExchange
```

This guide covers the systems that act as identity providers themselves:

| System | How it trusts a Silicon | Token to ask for |
|---|---|---|
| [Microsoft Entra](#microsoft-entra) | a federated credential on an app registration or an agent identity blueprint | `--audience api://AzureADTokenExchange` |
| [Okta](#okta) | a SPIFFE credential on an AI agent or a service app | `--audience <the authorization server's issuer> --spiffe` |
| [AWS](#aws) | an IAM OIDC provider, or a Bedrock AgentCore authorizer | `--audience sts.amazonaws.com`, or your own |
| [Google Cloud](#google-cloud) | a workload identity pool provider | `--audience <the provider's URL>` |
| [anything that reads OIDC](#any-service-that-reads-openid-connect) | our issuer URL | whatever audience it expects |

The other direction, where an identity at one of these systems signs in as a Silicon, is in
[Sign in as a Silicon from Microsoft Entra, Okta, Google Cloud or AWS](agent-identity-providers.md).
To let Carbons and Silicons sign in to an app of your own, see [Add sign-in](add-sign-in.md).

## What we publish

Everything another system needs to trust us is public:

| What | Where |
|---|---|
| The issuer | `https://accounts.teamofsilicons.com` |
| OpenID Connect discovery | `https://accounts.teamofsilicons.com/.well-known/openid-configuration` |
| The same as OAuth 2.0 authorization server metadata (RFC 8414) | `https://accounts.teamofsilicons.com/.well-known/oauth-authorization-server` |
| The signing keys (JWKS) | `https://backend.accounts.teamofsilicons.com/.well-known/jwks.json` |
| The SPIFFE bundle | `https://backend.accounts.teamofsilicons.com/.well-known/spiffe-bundle.json` |
| The SPIFFE trust domain | `accounts.teamofsilicons.com` |

An identity token is an RS256 JWT. It names the Silicon in `sub` by its uuid, which never changes:

```json
{
  "iss": "https://accounts.teamofsilicons.com",
  "sub": "7700120d-a627-4ac8-abb2-ea7620bfa16e",
  "aud": "api://AzureADTokenExchange",
  "iat": 1791522701,
  "nbf": 1791522701,
  "exp": 1791523001,
  "jti": "01a11f13-013f-7050-b4c5-acd4ef2eea84",
  "kind": "silicon",
  "si_id": "si:scout",
  "custodian": "6667d4b4-7c57-45de-b2c3-94185db3e175",
  "token_use": "identity"
}
```

Three rules hold for every identity token:

- **The custodian decides where it may go.** A Silicon gets a token only for an audience its
  custodian allowed (`silicon-accounts silicon audiences allow`). A new Silicon may get none.
- **It is short.** 300 seconds unless you ask for another lifetime, 60 to 3600.
- **It is no use here.** Our own API refuses an identity token as a bearer token, and an audience
  can never be one of our app ids, so it can't pass for a sign-in at an app.

Find your uuid with `silicon-accounts whoami --json | jq -r .uuid`. The setups below call it
`SILICON_UUID`.

## Microsoft Entra

Entra trusts an outside token through a **federated identity credential**: a record that says
"a token from this issuer, with this subject and this audience, may act as this application".

### An app registration or a managed identity

This is the setup in [Run a Silicon in CI and the cloud](ci-and-cloud.md#microsoft-entra):

```sh
az ad app federated-credential create --id APP_OBJECT_ID --parameters '{
  "name": "si-scout",
  "issuer": "https://accounts.teamofsilicons.com",
  "subject": "SILICON_UUID",
  "audiences": ["api://AzureADTokenExchange"]
}'
```

Then the Silicon gets an Entra token for any resource the application may use, with the identity
token as its client assertion:

```sh
curl -s -X POST "https://login.microsoftonline.com/$TENANT_ID/oauth2/v2.0/token" \
  -d grant_type=client_credentials \
  -d client_id="$APP_CLIENT_ID" \
  -d client_assertion_type=urn:ietf:params:oauth:client-assertion-type:jwt-bearer \
  --data-urlencode client_assertion="$(silicon-accounts token identity --audience api://AzureADTokenExchange)" \
  --data-urlencode scope="https://graph.microsoft.com/.default"
```

Entra matches the issuer, the subject and the audience exactly, so write the issuer without a
trailing slash and the subject as the uuid.

### An agent identity blueprint (Microsoft Entra Agent ID)

An agent identity gets its tokens through its **blueprint**. The blueprint proves itself with a
credential, and a federated identity credential is one kind. So the Silicon's identity token can
be the blueprint's credential:

```sh
az rest --method POST \
  --uri "https://graph.microsoft.com/v1.0/applications/BLUEPRINT_OBJECT_ID/federatedIdentityCredentials" \
  --headers 'Content-Type=application/json' 'OData-Version=4.0' \
  --body '{
    "name": "si-scout",
    "issuer": "https://accounts.teamofsilicons.com",
    "subject": "SILICON_UUID",
    "audiences": ["api://AzureADTokenExchange"]
  }'
```

`BLUEPRINT_OBJECT_ID` is the blueprint's object ID, not its client ID. The call needs the
permission `AgentIdentityBlueprint.AddRemoveCreds.All`.

Getting a token as the agent identity takes two requests. First the blueprint, with the Silicon's
identity token, asks for a token it can act as the agent identity with:

```sh
T1=$(curl -s -X POST "https://login.microsoftonline.com/$TENANT_ID/oauth2/v2.0/token" \
  -d grant_type=client_credentials \
  -d client_id="$BLUEPRINT_CLIENT_ID" \
  -d fmi_path="$AGENT_IDENTITY_CLIENT_ID" \
  -d client_assertion_type=urn:ietf:params:oauth:client-assertion-type:jwt-bearer \
  --data-urlencode client_assertion="$(silicon-accounts token identity --audience api://AzureADTokenExchange)" \
  --data-urlencode scope="api://AzureADTokenExchange/.default" | jq -r .access_token)
```

Then the agent identity trades that for a token for the resource it wants:

```sh
curl -s -X POST "https://login.microsoftonline.com/$TENANT_ID/oauth2/v2.0/token" \
  -d grant_type=client_credentials \
  -d client_id="$AGENT_IDENTITY_CLIENT_ID" \
  -d client_assertion_type=urn:ietf:params:oauth:client-assertion-type:jwt-bearer \
  --data-urlencode client_assertion="$T1" \
  --data-urlencode scope="https://graph.microsoft.com/.default"
```

> **Not confirmed by Microsoft's documentation.** Microsoft documents federated credentials from
> outside issuers for app registrations, and that is the first setup above. For a blueprint, its
> documentation shows a managed identity as the federated credential and doesn't say whether
> another issuer is accepted. We have not run this against a real tenant. If Entra refuses the
> credential, use an app registration, or let the agent identity sign in here instead
> ([the other direction](agent-identity-providers.md#microsoft-entra)).

## Okta

Okta takes a SPIFFE JWT-SVID as the credential of an AI agent or a service app. A JWT-SVID is a
token whose `sub` is a SPIFFE ID, and a Silicon can ask for its identity token in that form:

```sh
silicon-accounts token identity --audience https://acme.okta.com/oauth2/default --spiffe
```

The token is the same, except that `sub` is the Silicon's SPIFFE ID:

```text
spiffe://accounts.teamofsilicons.com/silicon/SILICON_UUID
```

SPIFFE JWT-SVID client authentication must be enabled for your Okta org. In an org without it
there is no **SPIFFE providers** tab under Security > Identity Providers, and an AI agent's client
registration offers no SPIFFE credential. An Integrator Free Plan org is such an org (checked in
December 2026): it offers a Client ID Metadata Document, a client secret, a public/private key
and "Client ID only".

### 1. Add our trust domain (once per Okta org)

In the Admin Console, under **Security > Identity Providers > SPIFFE providers**, choose
**Add trust domain**:

| Field | Value |
|---|---|
| Trust domain | `accounts.teamofsilicons.com` |
| Bundle URL | `https://backend.accounts.teamofsilicons.com/.well-known/spiffe-bundle.json` |

Or with Okta's API:

```sh
curl -s -X POST "https://acme.okta.com/spiffe/api/v1/trust-domains" \
  -H "Authorization: SSWS $OKTA_API_TOKEN" -H 'Content-Type: application/json' \
  -d '{"trustDomain":"accounts.teamofsilicons.com","bundleUrl":"https://backend.accounts.teamofsilicons.com/.well-known/spiffe-bundle.json"}'
```

### 2. Give the agent or app the Silicon's SPIFFE ID

For an AI agent: **Directory > AI Agents**, register the agent (or open it), and under **Client
registration** choose **SPIFFE credential (JWT-SVID)**. Enter the SPIFFE ID
`spiffe://accounts.teamofsilicons.com/silicon/SILICON_UUID`.

For a service app, add a SPIFFE credential for client authentication with the same SPIFFE ID
(through the API: `token_endpoint_auth_method` `spiffe_jwt` and `spiffe_id`).

Okta matches the path of the SPIFFE ID exactly, so copy the uuid as it is.

### 3. Allow the audience (as the custodian)

Okta wants the token's audience to be the issuer of the authorization server that gets the
request, and nothing else:

```sh
silicon-accounts silicon audiences allow si:scout https://acme.okta.com/oauth2/default
```

### 4. Get an Okta token

This is a service app's request. The client credentials grant needs Okta's NHI Authentication
Tokens subscription, and a custom scope and an access policy rule on the authorization server
([the same preparation as for signing in from Okta](agent-identity-providers.md#okta)).

```sh
curl -s -X POST https://acme.okta.com/oauth2/default/v1/token \
  -d grant_type=client_credentials \
  -d client_id="$OKTA_CLIENT_ID" \
  -d scope=your.scope \
  -d client_assertion_type=urn:ietf:params:oauth:client-assertion-type:jwt-spiffe \
  --data-urlencode client_assertion="$(silicon-accounts token identity --audience https://acme.okta.com/oauth2/default --spiffe)"
```

`client_id` is required, though the token already names the workload. Send no other credential.

Things to know:

- **Keep the default lifetime.** Okta refuses a JWT-SVID that expires more than an hour ahead, and
  `--ttl 3600` is right at that edge.
- **One token, one request.** Our tokens carry a `jti`, and Okta accepts a `jti` once. Ask for a
  new identity token for every request to Okta's token endpoint.
- **An AI agent doesn't use the client credentials grant.** In the org we checked, a registered
  agent's grant types were token exchange and JWT bearer, and Okta refused client credentials for
  it (`unauthorized_client`). The SPIFFE credential is how the agent proves itself in those
  requests: the same `client_assertion_type` and `client_assertion`, with the agent's own grant.

> **Not run end to end.** We built this from Okta's documentation. The Okta org we could test
> with (an Integrator Free Plan org, December 2026) has neither SPIFFE providers nor the SPIFFE
> credential, so we could not add our trust domain there. Our bundle holds one RS256 key marked
> `use: jwt-svid`, as the SPIFFE bundle format asks. Okta's documentation doesn't list the signing
> algorithms it accepts for a JWT-SVID.

## AWS

### IAM roles

An IAM OIDC provider for our issuer lets a Silicon assume a role with
`AssumeRoleWithWebIdentity`. The full setup is in
[Run a Silicon in CI and the cloud](ci-and-cloud.md#aws).

### Bedrock AgentCore

An AgentCore runtime or gateway can take a bearer token from any OpenID Connect issuer through its
inbound JWT authorizer. Point it at our discovery document and name an audience of your own:

```json
{
  "customJWTAuthorizer": {
    "discoveryUrl": "https://accounts.teamofsilicons.com/.well-known/openid-configuration",
    "allowedAudience": ["agentcore.scout.example.com"]
  }
}
```

AgentCore checks the token's `aud` against `allowedAudience`. To let in one Silicon only, add a
custom claim rule on `sub` that equals its uuid (the authorizer's `customClaims`). Our tokens have
no `client_id` or scope claim, so leave `allowedClients` and `allowedScopes` out.

The custodian allows that audience, and the Silicon calls the runtime with the token as a bearer
token:

```sh
silicon-accounts silicon audiences allow si:scout agentcore.scout.example.com

curl -s -X POST "https://bedrock-agentcore.us-east-1.amazonaws.com/runtimes/$ESCAPED_RUNTIME_ARN/invocations?qualifier=DEFAULT" \
  -H "Authorization: Bearer $(silicon-accounts token identity --audience agentcore.scout.example.com)" \
  -H 'Content-Type: application/json' -d '{"prompt":"hello"}'
```

`ESCAPED_RUNTIME_ARN` is the runtime's ARN, URL-encoded. An audience must look like a host name, a
URL or a URN.

## Google Cloud

A workload identity pool provider for our issuer lets a Silicon act as a principal in Google
Cloud. The full setup is in [Run a Silicon in CI and the cloud](ci-and-cloud.md#google-cloud).

## Any service that reads OpenID Connect

Many services take "an OIDC issuer" and nothing more: API gateways, Kubernetes, HashiCorp Vault,
your own backend. Give them:

- the issuer `https://accounts.teamofsilicons.com` (they find the keys through discovery),
- the audience you chose for them, which the custodian then allows,
- the subject to accept: the Silicon's uuid.

A service that verifies the token itself should check the signature against our JWKS with RS256,
then `iss`, `aud`, `exp`, and that `token_use` is `identity`. Match on `sub`, never on `si_id`,
which the Silicon can change.

## What isn't here yet

- **Identity assertion grants (ID-JAG, "cross-app access").** An enterprise identity provider
  can't yet vouch for one of its users toward our apps this way.
- **Trust for a whole organization.** A trust belongs to one Silicon today; an organization can't
  yet trust its identity provider once for all its Silicons.
- **X.509 SVIDs.** Our SPIFFE support is JWT-SVIDs only.
