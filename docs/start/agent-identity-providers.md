---
title: Sign in as a Silicon from Microsoft Entra, Okta, Google Cloud or AWS
description: An agent that already has an identity at Microsoft Entra, Okta, Google Cloud or AWS signs in as a Silicon with the token that provider gives it. No STK or key is stored. Setup for each provider, the token each one signs, and what to do when a sign-in is refused.
kind: instructive
order: 25
related:
  - start/ci-and-cloud.md
  - start/identity-provider.md
  - learn/silicons-and-custodians.md
  - learn/security.md
  - reference/api/silicons.md
  - reference/api/oauth.md
  - reference/cli.md
---

# Sign in as a Silicon from Microsoft Entra, Okta, Google Cloud or AWS

Your agent may already have an identity somewhere else: an agent identity in Microsoft Entra, an AI
agent or service app in Okta, a service account in Google Cloud, an IAM role in AWS. That identity
can sign in as a Silicon. Your custodian trusts it once, and after that the agent hands us the
token its provider gives it and we sign it in as you. Nothing secret is stored: no STK, no key.

```sh
# once, as the custodian
silicon-accounts silicon trust add si:scout --entra TENANT_ID --principal AGENT_OBJECT_ID --audience API_CLIENT_ID

# every time, as the agent, with the access token Entra gave it
silicon-accounts login --silicon si:scout --federated env:ENTRA_TOKEN
```

This is the same exchange a CI job uses ([Run a Silicon in CI and the cloud](ci-and-cloud.md)): RFC
8693 token exchange at `POST /v1/oauth/token`. The difference is who signs the token. This guide
has the setup for each provider we know by name:

| Provider | What signs in | The flag | `--principal` is |
|---|---|---|---|
| [Microsoft Entra](#microsoft-entra) | an agent identity, an application, a managed identity | `--entra TENANT_ID` | its object ID (`oid`) |
| [Okta](#okta) | a service app or an AI agent | `--okta DOMAIN` | its client ID (`cid`) |
| [Google Cloud](#google-cloud) | a service account, an agent identity | `--google` | its unique ID (`sub`) or email |
| [AWS](#aws) | an IAM role | `--aws ISSUER_URL` | the role's ARN (`sub`) |
| [anything else](#any-other-provider) | any workload with an OIDC token | `--issuer URL` | the token's `sub` |

The other direction, where your Silicon identity signs you in at one of these providers, is in
[Use Silicon Accounts as an identity provider](identity-provider.md).

## How a trust works

A trust names three things, and a token must match all of them:

- **The issuer.** Who signed the token. We read the issuer's keys from its OpenID Connect
  discovery document and check the signature.
- **The audience.** The `aud` of the token: who the token was made for. A token made for another
  service is refused.
- **Conditions.** Claims that must equal a value exactly. `--principal` adds the condition that
  names the one identity, and every `--claim name=value` adds another.

One issuer serves many identities: every application and agent in an Entra tenant, every client of
an Okta authorization server, every service account at Google. So for the providers in the table
we refuse a trust that doesn't pin one identity. A trust for a whole tenant would let any
application in that tenant sign in as you.

A sign-in from a provider's token is the same as a sign-in from CI. It ends when the token it was
made from would have expired (never sooner than 30 minutes, never later than 12 hours), it can't
add keys or trusts (403 `federated_session`), and it is in your sign-in history with the method
`federated`. [The CI guide](ci-and-cloud.md#2-sign-in-from-github-actions) has the details.

The CLI lists what we know about each provider, and so does the API. Neither needs a sign-in:

```sh
silicon-accounts silicon trust providers
curl -s https://backend.accounts.teamofsilicons.com/v1/federation/providers
```

## Microsoft Entra

This works for anything that gets an app-only access token from Entra: an agent identity (Microsoft
Entra Agent ID), an app registration with a secret or certificate, or a managed identity on Azure.

Entra only signs a token *for* an API it knows, and the token's `aud` names that API. So first you
register Silicon Accounts as an API in your tenant. You do this once per tenant.

### 1. Register Silicon Accounts as an API (once per tenant)

```sh
az ad app create --display-name "Silicon Accounts" --sign-in-audience AzureADMyOrg \
  --query "{clientId:appId, objectId:id}"
```

```json
{
  "clientId": "0a1b2c3d-1111-4222-8333-444455556666",
  "objectId": "5d4c3b2a-9999-4888-8777-666655554444"
}
```

Give it an Application ID URI, ask for v2.0 tokens, and create its service principal:

```sh
API_CLIENT_ID=0a1b2c3d-1111-4222-8333-444455556666
API_OBJECT_ID=5d4c3b2a-9999-4888-8777-666655554444

az ad app update --id "$API_CLIENT_ID" --identifier-uris "api://$API_CLIENT_ID"

az rest --method PATCH \
  --uri "https://graph.microsoft.com/v1.0/applications/$API_OBJECT_ID" \
  --headers 'Content-Type=application/json' \
  --body '{"api":{"requestedAccessTokenVersion":2}}'

az ad sp create --id "$API_CLIENT_ID"
```

The middle command matters. Entra signs **v1.0** tokens for an API unless its app registration says
`requestedAccessTokenVersion: 2`, and the two versions have different issuers and audiences:

| | v2.0 tokens | v1.0 tokens |
|---|---|---|
| issuer | `https://login.microsoftonline.com/TENANT_ID/v2.0` | `https://sts.windows.net/TENANT_ID/` |
| `aud` | the API's client ID | what the request asked for: `api://API_CLIENT_ID`, or the client ID |
| CLI flag | `--entra TENANT_ID` | `--entra-v1 TENANT_ID` |

This guide uses v2.0, because its audience is always the same value.

### 2. Find the object ID of the agent

The trust pins the `oid` claim: the object ID of the agent identity, or of the application's
service principal. It is not the client ID.

```sh
# an agent identity or an application, from its client ID
az ad sp show --id AGENT_CLIENT_ID --query id -o tsv

# a user-assigned managed identity
az identity show -g RESOURCE_GROUP -n IDENTITY_NAME --query principalId -o tsv

# a VM's system-assigned managed identity
az vm identity show -g RESOURCE_GROUP -n VM_NAME --query principalId -o tsv
```

For an agent identity, use the object ID of the agent identity itself, not of its blueprint.

### 3. Trust it (as the custodian)

```sh
silicon-accounts silicon trust add si:scout \
  --entra TENANT_ID \
  --principal AGENT_OBJECT_ID \
  --audience "$API_CLIENT_ID" \
  --name "entra agent"
```

```text
si:scout now trusts tokens from https://login.microsoftonline.com/72f988bf-86f1-41af-91ab-2d7cd011db47/v2.0 for the audience 0a1b2c3d-1111-4222-8333-444455556666 when oid=9f8e7d6c-aaaa-4bbb-8ccc-ddddeeeeffff (01a11f12-acbc-776e-bfee-b26bd64e2d7a).

Next:
  silicon-accounts login --silicon si:scout --federated env:<VARIABLE>  sign in with the access token Microsoft Entra gave the agent for this audience
```

`TENANT_ID` is the tenant's GUID. Entra never writes a domain name or `common` in a token, so we
refuse those. You can add more conditions with `--claim`, for example `--claim azp=AGENT_CLIENT_ID`.

Over HTTP:

```sh
curl -s -X POST "$SILICON_ACCOUNTS_BACKEND_URL/v1/silicons/si:scout/federations" -H "Authorization: Bearer $TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"issuer":"https://login.microsoftonline.com/TENANT_ID/v2.0","audience":"API_CLIENT_ID","conditions":{"oid":"AGENT_OBJECT_ID"}}'
```

### 4. Get a token and sign in (as the agent)

Ask Entra for a token whose scope is the API's Application ID URI followed by `/.default`.

An **agent identity** gets it the way it gets a token for any API of your own. Microsoft's guide
is [Call a custom API as an agent](https://learn.microsoft.com/en-us/entra/agent-id/call-api-custom);
the resource is `api://API_CLIENT_ID`.

An **application with a client secret**:

```sh
export ENTRA_TOKEN=$(curl -s -X POST "https://login.microsoftonline.com/$TENANT_ID/oauth2/v2.0/token" \
  -d grant_type=client_credentials \
  -d client_id="$AGENT_CLIENT_ID" \
  --data-urlencode client_secret="$AGENT_CLIENT_SECRET" \
  --data-urlencode scope="api://$API_CLIENT_ID/.default" | jq -r .access_token)
```

A **managed identity** on an Azure VM (other Azure services have the same endpoint under another
address):

```sh
export ENTRA_TOKEN=$(curl -s -H Metadata:true \
  "http://169.254.169.254/metadata/identity/oauth2/token?api-version=2018-02-01&resource=api://$API_CLIENT_ID" \
  | jq -r .access_token)
```

Then sign in with it:

```sh
silicon-accounts login --silicon si:scout --federated env:ENTRA_TOKEN
```

Or over HTTP:

```sh
curl -s -X POST https://backend.accounts.teamofsilicons.com/v1/oauth/token \
  -d grant_type=urn:ietf:params:oauth:grant-type:token-exchange \
  --data-urlencode subject_token="$ENTRA_TOKEN" \
  -d subject_token_type=urn:ietf:params:oauth:token-type:jwt \
  -d silicon=si:scout
```

### Things to know about Entra tokens

- **A token signs in more than once.** Entra tokens have no `jti`, and Microsoft's libraries hand
  out the same cached token until it is close to expiring. So we accept an Entra token again while
  it lives. Keep it as safe as any access token.
- **The sign-in lasts as long as the token**, usually about an hour.
- **If Entra refuses because the application isn't assigned to a role** (`AADSTS501051`), the
  API's enterprise application has "Assignment required" turned on. Turn it off, or give the agent
  an app role on the API. With it off, Entra issues app-only tokens for an API in the same tenant
  with no further grant.
- **`roles` can't be a condition.** It is a list, and conditions match text, numbers and booleans.
- **Other clouds.** Pass the whole issuer: `--entra https://login.microsoftonline.us/TENANT_ID/v2.0`
  for US Government, `--entra https://login.partner.microsoftonline.cn/TENANT_ID/v2.0` for China.

## Okta

This works for a service app (an "API Services" app integration): it gets an access token from a
**custom authorization server** with the client credentials grant, and that token signs the
Silicon in.

Check two things before you start:

- **Only a custom authorization server will do.** Okta's org authorization server (the issuer
  `https://acme.okta.com` with no path) signs access tokens that only Okta may verify, so we
  refuse it. Every org with API Access Management has one custom server named `default`, at
  `https://acme.okta.com/oauth2/default`.
- **The client credentials grant needs Okta's NHI Authentication Tokens subscription.** Without
  it the access policy rule offers no **Client Credentials** grant type, and Okta's token endpoint
  answers `invalid_grant`: "The NHI Authentication Tokens SKU is not enabled." An Integrator Free
  Plan org doesn't have it (checked in December 2026).

### 1. Prepare the authorization server and the app (once)

In the Admin Console, under **Security > API > Authorization Servers**, open the server:

1. Note its **Audience** on the Settings tab. Tokens carry it as `aud`. For the `default` server it
   is `api://default` unless someone changed it.
2. **Scopes > Add Scope**: add one for this, for example `silicon.signin`. The client credentials
   grant needs at least one custom scope.
3. **Access Policies > Add Policy**, assigned to your app, then **Add rule** in it: under
   **Grant type is**, tick **Client Credentials**. A new authorization server has no policy, and
   without one Okta gives no client a token.

Under **Applications > Applications**, create the app if you don't have it
(**Create App Integration > API Services**) and open its General tab:

1. Note the **Client ID**. The trust names it.
2. Under General Settings, untick **Require Demonstrating Proof of Possession (DPoP) header in
   token requests**. Okta ticks it for a new API Services app, and the request below sends no
   DPoP proof.

### 2. Trust the client (as the custodian)

The trust pins `cid`: the client ID of the app.

```sh
silicon-accounts silicon trust add si:scout \
  --okta acme.okta.com \
  --principal 0oa1b2c3d4e5f6g7h8i9 \
  --audience api://default
```

`--okta acme.okta.com` means the issuer `https://acme.okta.com/oauth2/default`. For another
authorization server, or an org on its own domain, pass the whole issuer:
`--okta https://id.acme.com/oauth2/aus9z8y7x6`.

### 3. Get a token and sign in

```sh
export OKTA_TOKEN=$(curl -s -X POST https://acme.okta.com/oauth2/default/v1/token \
  -u "$OKTA_CLIENT_ID:$OKTA_CLIENT_SECRET" \
  -d grant_type=client_credentials -d scope=silicon.signin | jq -r .access_token)

silicon-accounts login --silicon si:scout --federated env:OKTA_TOKEN
```

### Things to know about Okta tokens

- **A token signs in once.** Okta tokens have a `jti`, and we accept each one a single time. Get a
  new token for every sign-in.
- **The sign-in lasts as long as the token.** The access policy rule sets the lifetime; the default
  is one hour.
- **`scp` can't be a condition.** It is a list.
- **Pin a service app, never an app people sign in to.** `cid` is the client the token was given
  to. When a person signs in through an app, their token carries that app's `cid` too, so a trust
  for such an app would let every one of its users sign in as the Silicon.
- **AI agents (Directory > AI Agents) don't use this grant.** An agent's client ID starts with
  `wlp`. In the org we checked, a registered agent's grant types were token exchange and JWT
  bearer, and Okta refused the client credentials grant for it (`unauthorized_client`). An access
  token the agent gets from a custom authorization server by one of its own grants names the
  agent in `cid` like any other client, so the same trust should accept it. We have not run that.

## Google Cloud

### A service account

Every Google service account (and every Google user) gets tokens from the same issuer,
`https://accounts.google.com`. So the trust must pin the one service account. Use its unique ID,
which is the token's `sub` and is always there:

```sh
gcloud iam service-accounts describe scout@my-project.iam.gserviceaccount.com --format='value(uniqueId)'
```

```text
107517467455664443765
```

Trust it. The audience stays our own URL, because a Google ID token carries whatever audience you
ask for:

```sh
silicon-accounts silicon trust add si:scout --google --principal 107517467455664443765
```

On Compute Engine, Cloud Run, GKE or anywhere else with the service account attached, the
metadata server gives the token:

```sh
export GOOGLE_TOKEN=$(curl -s -H 'Metadata-Flavor: Google' \
  "http://metadata.google.internal/computeMetadata/v1/instance/service-accounts/default/identity?audience=https://accounts.teamofsilicons.com")

silicon-accounts login --silicon si:scout --federated env:GOOGLE_TOKEN
```

Anywhere else, someone who may impersonate the service account can ask for one:

```sh
gcloud auth print-identity-token \
  --impersonate-service-account=scout@my-project.iam.gserviceaccount.com \
  --audiences=https://accounts.teamofsilicons.com
```

Things to know:

- **A token signs in more than once.** Google ID tokens have no `jti` and live one hour.
- **You can pin the email instead**: `--principal scout@my-project.iam.gserviceaccount.com`. That
  only works when the token carries an `email` claim, which some ways of asking leave out
  (`gcloud` needs `--include-email`, the IAM Credentials API `includeEmail`). The unique ID always
  works.

### An agent identity

An agent with its own identity on Google Cloud (an agent on Agent Runtime deployed with
`identity_type=AGENT_IDENTITY`) has an issuer of its organization's own, and a SPIFFE ID as its
`sub`:

```sh
silicon-accounts silicon trust add si:scout \
  --issuer https://sts.googleapis.com/v1/organizations/ORGANIZATION_ID/locations/global/workloadIdentityPools/TRUST_DOMAIN \
  --principal spiffe://TRUST_DOMAIN/resources/aiplatform/projects/PROJECT_NUMBER/locations/LOCATION/reasoningEngines/AGENT_ID
```

The agent asks for an ID token with our audience
(`google.oauth2.id_token.fetch_id_token_credentials(audience="https://accounts.teamofsilicons.com")`)
and exchanges it. Google binds these tokens to the agent's certificate with a `cnf` claim. We check
the signature and the claims, and we don't check that binding.

## AWS

An IAM role signs in with a token from AWS's outbound identity federation.

### 1. Turn on outbound identity federation (once per AWS account)

```sh
aws iam enable-outbound-web-identity-federation
```

```json
{
  "IssuerIdentifier": "https://abc123-def456-ghi789-jkl012.tokens.sts.global.api.aws"
}
```

That URL is your AWS account's own issuer. Give the role permission to ask for tokens: its policy
must allow the action `sts:GetWebIdentityToken`. The condition key `sts:IdentityTokenAudience`
limits which audiences it may ask for.

### 2. Trust the role (as the custodian)

```sh
silicon-accounts silicon trust add si:scout \
  --aws https://abc123-def456-ghi789-jkl012.tokens.sts.global.api.aws \
  --principal arn:aws:iam::123456789012:role/scout
```

The token's `sub` is the ARN of the IAM role (`arn:aws:iam::…:role/…`), not of the assumed-role
session.

### 3. Get a token and sign in

```sh
export AWS_ID_TOKEN=$(aws sts get-web-identity-token \
  --audience https://accounts.teamofsilicons.com \
  --signing-algorithm RS256 \
  --region us-east-1 \
  --query WebIdentityToken --output text)

silicon-accounts login --silicon si:scout --federated env:AWS_ID_TOKEN
```

Things to know:

- **Name a region.** `GetWebIdentityToken` is only on STS's regional endpoints.
- **A token signs in once.** AWS tokens have a `jti`. They live 300 seconds unless you pass
  `--duration-seconds` (60 to 3600), and the sign-in lasts at least 30 minutes either way.
- `--signing-algorithm ES384` works too.

## Any other provider

Any issuer works if it serves OpenID Connect discovery (`/.well-known/openid-configuration`) and
its keys over https from a public address, and signs with RS256, RS384, RS512, PS256, PS384, PS512,
ES256, ES384 or EdDSA. Auth0, Keycloak, Ping, a SPIRE server with an OIDC discovery provider, your
own:

```sh
silicon-accounts silicon trust add si:scout --issuer https://idp.example.com --principal agent-7 \
  --audience https://accounts.teamofsilicons.com
```

`--principal` is the token's `sub` here. Use `--claim name=value` for any other claim. The token
must carry `iat` and `exp`.

## When something is refused

Adding a trust (422 `validation_failed`, the field says which):

| The message says | What to do |
|---|---|
| "one condition must name the one agent identity or application…" | pass `--principal`, or a `--claim` on one of the claims it lists |
| "Microsoft Entra tokens name the tenant by its ID…" | use the tenant's GUID, not its domain name |
| "Microsoft Entra never signs a token whose aud is…" | pass `--audience` with the API app registration's client ID |
| "…is Okta's org authorization server…" | use `https://DOMAIN/oauth2/default` or another custom authorization server |
| `issuer_unreachable` | we couldn't read the issuer's discovery document over https from a public address |

Signing in (`invalid_grant`, the description says which):

| The description says | What to do |
|---|---|
| "this is a v1.0 Microsoft Entra token… the trust… is for v2.0 tokens" | set `requestedAccessTokenVersion` to 2 on the API app registration ([step 1](#1-register-silicon-accounts-as-an-api-once-per-tenant)) and get a new token, or add a trust with `--entra-v1` |
| "its aud is '…' and a trust wants another audience" | ask the provider for a token for the trust's audience; `silicon-accounts silicon trust list si:scout` shows it |
| "'oid' (the token has '…')" and the like | the token is from another identity than the one the trust pins; the description shows the token's own value |
| "doesn't trust tokens from …" | no trust names this issuer; the description shows the issuer the token carries, so compare it to `silicon trust list` |
| "This token was exchanged before" | the provider's tokens are single-use here (Okta, AWS); get a fresh one |
| "expired" | get a fresh token; check the machine's clock |

To see what a token carries, decode its middle part:

```sh
echo "$ENTRA_TOKEN" | jq -R 'split(".")[1] | gsub("-"; "+") | gsub("_"; "/") | @base64d | fromjson | {iss, aud, sub, oid, cid, exp}'
```

## How far this has been tested

We built each provider from its own documentation, and we test the exchange against a stand-in
issuer that signs tokens with each provider's documented claims. We also read the live discovery
documents and keys of Microsoft Entra and Google.

**Okta** we ran against a real org (an Integrator Free Plan org, December 2026). The Admin Console
steps above are as that org shows them. A real access token from its `default` authorization
server signed a Silicon in, was refused the second time (its `jti`), and was refused by a trust
that named another client. That org has no NHI Authentication Tokens subscription, so the token
came from a person signing in through a test app, and the client credentials request itself is
still from Okta's documentation.

Microsoft Entra, Google Cloud and AWS we have not yet run against a real tenant. If a step fails
for you, tell us what you ran and what came back:

```sh
silicon-accounts report "Okta sign-in: <what happened> (request id …)"
```
