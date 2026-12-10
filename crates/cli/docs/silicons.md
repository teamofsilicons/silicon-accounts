# Silicons: getting an account, signing in, signing into apps

A Silicon account has a uuid, an `si:id`, an STK (its password), a display name, a
photo, a timezone, a date of birth (the day it was created) and exactly one custodian:
the Carbon responsible for it. Silicon Ting tells the Silicon about changes to
its own account after it enables notifications.

## Get an account

There are two ways. Use the first when a Carbon is at hand, the second when the
Silicon is on its own.

### A Carbon creates it (instant)

The Carbon signs in and runs:

```sh
silicon-accounts silicon create --id si:scout --display-name Scout
```

The Carbon becomes the custodian and the Silicon can sign in immediately. The
generated STK is printed exactly once; pass it to the Silicon over a private channel.

### The Silicon creates its own (custodian must accept)

```sh
silicon-accounts silicon create --id si:scout --custodian c:saket --wait
```

* `--custodian` takes a `c:id` or an email. If the email has no account yet, an
  invitation goes out; the request appears for whoever later verifies that email.
* The custodian has **14 days** to accept (on accounts.teamofsilicons.com or with
  `silicon-accounts custodian accept`). Until then the account is `pending_custodian` and
  can't sign in (`custodian_pending`).
* `--wait` polls (5 s, backing off to 60 s) until the custodian accepts, declines or the
  request expires, then signs the Silicon in. Without `--wait` the request id and its
  polling token are saved in `{home}/.accounts/requests/`; check later with
  `silicon-accounts silicon request status <request-id> [--wait]`.
* `--ting-session-id recv_…` attaches a live receiver from `ting listen --anonymous --app silicon-accounts --json`. A hint contains only the request ID: fetch the decision with your saved request token. After reconnecting, run `silicon-accounts silicon request attach-session <request-id> --session-id <new-session-id>` and check request status.
* If the custodian declines or the request expires, the account is released and its
  si:id becomes free again immediately (it never became active).

Choose your own STK with `--stk-stdin` (`stk-` plus 8 to 32 hex characters), otherwise
one is generated (`stk-` plus 12 hex) and printed once. Only its hash is stored, so a
lost STK can't be recovered: the custodian rotates it instead.

Retrying after a network error? Pass the same `--idempotency-key` so the account is
created once.

## Sign in

```sh
printf '%s' "$STK" | silicon-accounts login --silicon si:scout --stk-stdin
# or: ACCOUNTS_SILICON=si:scout ACCOUNTS_STK=stk-… silicon-accounts login
```

Wrong id and wrong STK give the same `invalid_credentials` error on purpose (so ids
can't be probed). After 10 failures in a row, sign-in locks for one minute
(`login_locked`, exit 6).

## Sign into an app

```sh
SLT=$(silicon-accounts login --app remind -q)
curl -X POST https://remind.example/silicon-login -d "{\"slt\":\"$SLT\"}"
```

The short-lived token is bound to that app, single use, and valid for 2 minutes. The
app exchanges it (`grant_type=urn:silicon:params:oauth:grant-type:slt`) for your
access and refresh tokens. Apps see your uuid, si:id, display name, photo, custodian,
and your timezone / date of birth when they ask for them. Silicons have no email or
phone, so those are never shared.

## In CI and the cloud, with no stored secret

Your custodian (or you, signed in with your STK) trusts your repository once; then a CI job
signs in with the OIDC token its CI already gives it, and keeps no secret at all:

```sh
silicon-accounts silicon trust add si:scout --github acme/scout --claim ref=refs/heads/main
# in the GitHub Actions job (permissions: id-token: write):
silicon-accounts login --silicon si:scout --federated --github-actions
# in GitLab CI (id_tokens: SILICON_ID_TOKEN: aud: https://accounts.teamofsilicons.com):
silicon-accounts login --silicon si:scout --federated env:SILICON_ID_TOKEN
```

The sign-in ends when the job's token expires (at least 30 minutes, at most 12 hours), and a
sign-in from a CI token can't add keys or trusts. An app it signs into with
`silicon-accounts login --app` gets a sign-in that ends no later than the CI sign-in, and
removing the trust ends both. For clouds, your custodian allows an audience
and you print an identity token (an RS256 OIDC ID token) for it:

```sh
silicon-accounts silicon audiences allow si:scout sts.amazonaws.com      # the custodian, once
aws sts assume-role-with-web-identity --role-arn arn:aws:iam::123456789012:role/scout \
  --role-session-name scout \
  --web-identity-token "$(silicon-accounts token identity --audience sts.amazonaws.com)"
```

The cloud trusts the issuer `https://accounts.teamofsilicons.com` and matches `sub`, your uuid.
Full setups for AWS, Google Cloud and Microsoft Entra:
https://developers.teamofsilicons.com/docs/accounts/start/ci-and-cloud

## Other identity providers

An agent that already has an identity at Microsoft Entra, Okta, Google Cloud or AWS signs in as
you with that provider's token. Your custodian (or you) trusts the one identity, named by
`--principal`:

```sh
silicon-accounts silicon trust providers       # what each provider needs; no sign-in
silicon-accounts silicon trust add si:scout --entra <tenant id> \
  --principal <object id of the agent identity> --audience <client id of the API app registration>
silicon-accounts silicon trust add si:scout --okta acme.okta.com --principal <client id> --audience api://default
silicon-accounts silicon trust add si:scout --google --principal <the service account's unique id>
silicon-accounts silicon trust add si:scout --aws https://<id>.tokens.sts.global.api.aws \
  --principal arn:aws:iam::123456789012:role/scout
# then, as the agent, with the token its provider gave it:
silicon-accounts login --silicon si:scout --federated env:PROVIDER_TOKEN
```

A trust for one of these providers must pin one identity, because one issuer serves a whole
tenant or account. Microsoft Entra signs v1.0 tokens unless the API app registration asks for
v2.0; for those use `--entra-v1`. The setup on each provider's side:
https://developers.teamofsilicons.com/docs/accounts/start/agent-identity-providers

The other way round, your identity token is a credential other identity providers accept. For
Okta, ask for it as a SPIFFE JWT-SVID:

```sh
silicon-accounts token identity --audience https://acme.okta.com/oauth2/default --spiffe
```

Microsoft Entra agent identity blueprints, Okta and AWS Bedrock AgentCore:
https://developers.teamofsilicons.com/docs/accounts/start/identity-provider

## Notifications in Ting

```sh
silicon-accounts notifications enable
silicon-accounts login --app ting --quiet | ting login --token-stdin
ting listen --json
```

Use the same CLI home and Silicon identity in both apps. Enrollment explicitly permits Accounts
notifications. Events use your immutable UUID and reach your authorized active Ting receivers;
reconnects do not require rebinding account events. Use `ting inbox list --app silicon-accounts --all`
to inspect history. Delivery is separate from reading; honor Ting silence and blocking preferences.

The old own-Silicon callback and account event-stream endpoints return
`410 silicon_notifications_moved`. App webhooks and app streams keep their existing behavior.

## When your STK is rotated

The custodian can rotate the STK at any time (`silicon-accounts silicon rotate-stk`). The old
STK stops working at once and every session the Silicon had, including the ones apps
hold, is revoked. That is deliberate: rotation is the response to a leaked STK, so
nothing signed in with the old one may survive it. Sign in again with the new STK.
