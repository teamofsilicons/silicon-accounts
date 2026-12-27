"""Signing in with Google and Apple, and connecting them to an account.

The stand-in for other services answers for both. Each answer of theirs is made here, with a key made
for this run: the address the browser is sent to says what has to be in it."""

import functools
import json
import os
import time
import urllib.parse

from _keys import Key, b64, claims_of
from api_test import REDIRECT, SITE, Browser, Caller, story

CALLBACK = "/v1/oauth/callback/{provider}"


@functools.cache
def key():
    return Key("rsa")


def query(url):
    return {k: v[0] for k, v in urllib.parse.parse_qs(urllib.parse.urlparse(url).query).items()}


def consent(t, provider, authorize_url, person, signer=None):
    """The Carbon agrees at the provider. Returns what the browser brings back."""
    asked = query(authorize_url)
    issuer = os.environ[{"google": "ACCOUNTS_GOOGLE_ISSUERS", "apple": "ACCOUNTS_APPLE_ISSUER"}[provider]]
    now = int(time.time())
    token = (signer or key()).jwt({"iss": issuer, "aud": asked["client_id"], "nonce": asked["nonce"], "iat": now, "exp": now + 300,
                       "email_verified": True, **person})
    t.neighbour(f"/{provider}/jwks", 200, {"keys": [key().jwk()]})
    t.neighbour(f"/{provider}/token", 200, {"access_token": "example-only", "token_type": "Bearer", "expires_in": 300, "id_token": token})
    return {"code": f"example-only-{b64(os.urandom(9))}", "state": asked["state"]}


def begin(t, b, provider):
    t.app("mint", signin_defaults={"redirect_uris": [REDIRECT], "methods": {"email": True, "google": True, "apple": True}})
    flow = t.call("POST /v1/flows", b, body={"app_id": "mint", "redirect_uri": REDIRECT, "state": "s1"}, probe=False)["flow"]
    t.check(provider in flow["methods"], f"{provider} is offered", flow["methods"])
    return flow["id"], t.call("POST /v1/flows/{id}/oauth/{provider}", b, id=flow["id"], provider=provider)["authorize_url"]


def back(t, b, provider, answer, **more):
    """The browser comes back from the provider. Every answer works once, so nothing else may try it."""
    if provider == "apple":  # sends a form from its own site, so the browser's cookies come only with the next page
        t.call(f"POST {CALLBACK}", Caller(), provider=provider, form=answer, probe=False)
        answer = query(t.last.headers["Location"])
    t.call(f"GET {CALLBACK}", b, provider=provider, query=answer, probe=False, **more)
    return t.last.headers["Location"]


def signed_up(t, b, provider, name, **answer):
    """Somebody new comes with a provider and gets an account."""
    person = {"sub": f"{provider}-{name}", "email": f"{name}@{provider}.example.test", "name": name.title()}
    flow, url = begin(t, b, provider)
    where = back(t, b, provider, {**consent(t, provider, url, person), **answer})
    t.check(where.endswith(f"/authorize/flow/{flow}"), "back at the sign-in page")
    now = t.call("GET /v1/flows/{id}", b, id=flow, probe=False)["flow"]
    t.check(now["step"] == "signup", "somebody new signs up", now)
    t.call("POST /v1/flows/{id}/signup", b, id=flow, probe=False, body={
        "display_name": name.title(), "id": f"c:{name}", "timezone": "Asia/Kolkata", "dob": "1990-01-02"})
    me = t.call("GET /v1/me", b, probe=False)
    t.check([e["email"] for e in me["emails"]] == [person["email"]], "the address needs no code", me["emails"])
    again = Browser()
    flow, url = begin(t, again, provider)
    back(t, again, provider, consent(t, provider, url, person))
    now = t.call("GET /v1/flows/{id}", again, id=flow, probe=False)["flow"]
    t.check(now["signed_in_as"]["uuid"] == me["uuid"], "the second time it is a sign-in", now)


@story("Sign up and sign in with Google")
def google(t):
    b = Browser(stranger=t.carbon("eve"))
    signed_up(t, b, "google", "gina")
    sent = query("?" + t.asked("/google/token")[-1]["body"])
    t.check(sent["client_id"] == os.environ["ACCOUNTS_GOOGLE_CLIENT_ID"] and sent["code_verifier"], "what Google was asked")
    t.check(sent["redirect_uri"].endswith("/api/v1/oauth/callback/google"), "with our address")


@story("Sign up and sign in with Apple")
def apple(t):
    b = Browser(stranger=t.carbon("eve"))
    signed_up(t, b, "apple", "alma", user=json.dumps({"name": {"firstName": "Alma", "lastName": "Example"}}))
    sent = query("?" + t.asked("/apple/token")[-1]["body"])
    header, claims = claims_of(sent["client_secret"])
    t.check(header["alg"] == "ES256" and claims["sub"] == os.environ["ACCOUNTS_APPLE_SERVICES_ID"], "how we showed who we are")


@story("What a sign-in with Google refuses")
def refused(t):
    eve, person = t.carbon("eve"), {"sub": "google-rosa", "email": "rosa@google.example.test"}
    b = Browser(stranger=eve)
    flow, url = begin(t, b, "google")
    answer = consent(t, "google", url, person)
    back(t, eve, "google", answer, expect=403)  # a link that somebody else started
    back(t, b, "google", answer, expect=400)  # which also ends it for the one who did
    for what, wrong in (("for another sign-in", {"nonce": "another"}), ("for another service", {"aud": "another"}),
                        ("from somebody else", {"iss": "https://accounts.example"}), ("from long ago", {"exp": int(time.time()) - 3600}),
                        ("with another signature", {})):
        flow, url = begin(t, b, "google")
        back(t, b, "google", consent(t, "google", url, {**person, **wrong}, None if wrong else Key("rsa")))
        now = t.call("GET /v1/flows/{id}", b, id=flow, probe=False)["flow"]
        t.hidden(now["step"] == "choose_method" and now["error"] and not now.get("signed_in_as"), f"an answer {what} signs in")


@story("Connect Google and Apple to an account, and take them off")
def connect(t):
    lila, eve = t.carbon("lila"), t.carbon("eve")
    for provider in ("google", "apple"):
        start = "POST /v1/me/identities/{provider}"
        person = {"sub": f"{provider}-lila", "email": f"lila@{provider}.example.test"}
        url = t.call(start, lila, provider=provider, body={})["authorize_url"]
        back(t, eve, provider, consent(t, provider, url, person), expect=403)
        t.hidden(t.call("GET /v1/me/identities", lila)["items"] == [], "an answer from another browser")
        url = t.call(start, lila, provider=provider, body={})["authorize_url"]
        where = back(t, lila, provider, consent(t, provider, url, person))
        t.check(where.startswith(SITE) and query(where).get("linked") == provider, "back at the account site", where.split("?")[0])
        listed = t.call("GET /v1/me/identities", lila)["items"]
        t.check([i["subject"] for i in listed] == [person["sub"]], "it is connected", listed)
        url = t.call(start, eve, provider=provider, body={})["authorize_url"]
        where = back(t, eve, provider, consent(t, provider, url, person))
        t.hidden("link_error" in query(where), "somebody else connects the same one")
        t.call("DELETE /v1/me/identities/{provider}/{subject}", lila, provider=provider, subject=person["sub"])
        t.check(t.call("GET /v1/me/identities", lila)["items"] == [], "it is off")
