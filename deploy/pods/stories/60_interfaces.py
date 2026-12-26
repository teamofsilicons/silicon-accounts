"""Silicon Interfaces: registering one, signing in through it, and accounts managed through it."""

import base64
import hashlib
import os
import urllib.parse

from _loose import loose
from _pictures import png
from api_test import Service, Token, story
from two_copies import sql

ACCOUNT = "silicon-account-management"  # the app through which an Interface manages accounts
VERIFIER = base64.urlsafe_b64encode(os.urandom(48)).decode()
PROOF_KEY = {
    "code_challenge": base64.urlsafe_b64encode(hashlib.sha256(VERIFIER.encode()).digest()).decode().rstrip("="),
    "code_challenge_method": "S256",
}


def registry():
    return Service(os.environ["ACCOUNTS_INTERFACES_INTERNAL_TOKEN"])


def described(owner, name, **more):
    """What Silicon Interfaces sends about an Interface."""
    return {
        "interface_id": name, "actor_uuid": owner.uuid, "revision": 1, "name": name.title(), "kind": "unverified",
        "app_ids": ["notes-api"], "redirect_uris": [f"https://{name}.example/callback"],
        "allowed_origins": [f"https://{name}.example"], "branding": {}, "signin_config": {},
        "app_descriptions": {}, "active": True, **more,
    }


def interface(t, name, **more):
    """An Interface: its id and its backend's secret. The stranger is the backend of another one."""
    if name not in t.apps:
        t.app("notes-api")
        made = t.call("POST /v1/internal/interfaces/sync", registry(), key=f"{name}-1", probe=False,
                      body=described(t.carbon("ines"), name, **more))
        t.apps[name] = Token(made["interface_secret"])
        t.apps[name].name = name
        if name != "tomato":
            t.apps[name].stranger = interface(t, "tomato", app_ids=["notes-api", ACCOUNT])
    return t.apps[name]


def query(url):
    return {k: v[0] for k, v in urllib.parse.parse_qs(urllib.parse.urlparse(url).query).items()}


def exchange(t, who, code, key, **more):
    return t.call("POST /v1/interface-auth/token", key=key, body={
        "interface_id": who.name, "grant_type": "authorization_code", "client_secret": who.token, "code": code,
        "redirect_uri": f"https://{who.name}.example/callback", "code_verifier": VERIFIER}, **more)


def sign_in(t, who, person, key, scopes=None):
    """A signed-in Carbon comes to an Interface, agrees, and its backend gets the session."""
    flow = t.call("POST /v1/interface-auth/flows", person, body={
        "interface_id": who.name, "redirect_uri": f"https://{who.name}.example/callback", "state": "s1", **PROOF_KEY})
    done = t.call("POST /v1/interface-auth/flows/{flow}/decision", person, flow=flow["flow_id"],
                  body={"approve": True, "optional_scopes": scopes or {}})
    back = query(done["redirect_to"])
    t.check(back["state"] == "s1", "back to the Interface")
    return exchange(t, who, back["code"], key)


def active(t, who, refresh_token):
    return t.call("POST /v1/interface-auth/introspect", body={
        "interface_id": who.name, "client_secret": who.token, "refresh_token": refresh_token})


@story("An Interface is registered and changed")
def register(t):
    ines, us = t.carbon("ines"), registry()
    t.app("notes-api")
    sync, first = "POST /v1/internal/interfaces/sync", described(ines, "carrot")
    made = t.call(sync, us, key="carrot-1", body=first, mine=True)
    t.check(made["interface_secret"].startswith("sif_secret_"), "its backend gets a secret")
    t.check(t.call(sync, us, key="carrot-1", body=first) == made, "the same request again gives the same answer")
    t.call(sync, us, key="carrot-1", body={**first, "name": "Another"}, expect=409)
    t.call("POST /v1/internal/interfaces/sync/ack", us, body={"interface_id": "carrot", "key": "carrot-1"}, mine=True)
    t.check(t.call("GET /v1/interface-auth/{id}/info", id="carrot")["name"] == "Carrot", "its sign-in page knows the name")
    who = t.call("GET /v1/internal/interfaces/accounts/{id}", us, id=ines.id)
    t.check(who["uuid"] == ines.uuid, "the owner, found by id")

    asked = t.call("POST /v1/internal/interfaces/{id}/requests", us, id="carrot", key="ask-1", body={
        "actor_uuid": ines.uuid, "kind": "verified", "reason": "Example only."})
    listed = t.call("GET /v1/internal/interfaces/{id}/requests", us, id="carrot", query={"actor_uuid": ines.uuid})
    t.check([r["id"] for r in listed["requests"]] == [asked["request"]["id"]], "the wish for a higher tier is kept")
    eligible = lambda: t.call("GET /v1/internal/interfaces/eligibility/{uuid}", us, uuid=ines.uuid)["verified"]
    second = {**first, "kind": "verified", "revision": 2}
    t.check(not eligible(), "but it changes nothing by itself")
    t.call(sync, us, key="carrot-2", body=second, expect=403)
    allow(ines)
    t.check(eligible(), "until an operator allows it")
    t.check(t.call(sync, us, key="carrot-2", body=second)["kind"] == "verified", "now it is verified")

    callback = "https://carrot.cells.example/interface-auth/callback"
    third = {**second, "revision": 3, "redirect_uris": [*first["redirect_uris"], callback],
             "cell_broker": {"cell_id": "carrot-cell", "callback_url": callback, "generation": 1}}
    reconcile = lambda key, **more: t.call("POST /v1/internal/interfaces/sync/reconcile", us, key=key, body=third, **more)["status"]
    t.check(reconcile("carrot-3", mine=True) == "cancelled", "a lost request is given up")
    t.call(sync, us, key="carrot-3", body=third, expect=409)
    t.call(sync, us, key="carrot-4", body=third)
    t.check(reconcile("carrot-4") == "committed", "one that arrived stays")


def allow(owner):
    sql(None, "insert into interface_creator_eligibility(account_uuid, verified, trusted) "
        f"values ('{owner.uuid}', true, false) on conflict (account_uuid) do update set verified = true")


@story("A Carbon signs in through an Interface and ends it")
def through(t):
    iris, potato, tomato = t.carbon("iris"), interface(t, "potato"), interface(t, "tomato")
    first = sign_in(t, potato, iris, "iris-1")
    t.check(first["account"]["uuid"] == iris.uuid, "it is the Carbon")
    app = Token(first["apps"]["notes-api"]["access_token"])
    t.check(t.call("GET /v1/userinfo", app, probe=False)["sub"] == iris.uuid, "its app has a token too")
    fresh = t.call("POST /v1/interface-auth/token", key="iris-2", body={
        "interface_id": "potato", "grant_type": "refresh_token", "client_secret": potato.token,
        "refresh_token": first["refresh_token"]})
    t.check(active(t, potato, fresh["refresh_token"])["account"]["uuid"] == iris.uuid, "the session is live")
    t.hidden(active(t, tomato, fresh["refresh_token"]) == {"active": False}, "another Interface's session")
    t.call("POST /v1/interface-auth/introspect", probe=False, expect=401, body={
        "interface_id": "potato", "client_secret": tomato.token, "refresh_token": fresh["refresh_token"]})

    listed = t.call("GET /v1/me/interface-sessions", iris)["sessions"]
    t.check([s["session_id"] for s in listed] == [first["session_id"]], "the Carbon sees it", listed)
    t.call("DELETE /v1/me/interface-sessions/{session}", iris, session=first["session_id"])
    t.check(active(t, potato, fresh["refresh_token"]) == {"active": False}, "the session has ended")
    t.call("GET /v1/userinfo", Token(fresh["apps"]["notes-api"]["access_token"]), probe=False, expect=401)

    remove = lambda who: t.call("DELETE /v1/me/interfaces/{id}", who, id="potato", open="everybody removes only their own sign-ins")
    again = sign_in(t, potato, iris, "iris-3")["refresh_token"]
    with loose(t, "DELETE /v1/me/interfaces/{id}", paths=("id",)):
        remove(t.carbon("eve"))
    t.hidden(active(t, potato, again)["active"], "somebody else ends the Carbon's sign-in")
    t.check(remove(iris)["revoked_sessions"] == 1, "the Interface is removed")
    t.check(not active(t, potato, again)["active"], "and signed out")

    again = {"interface_id": "potato", "client_secret": potato.token, "refresh_token": sign_in(t, potato, iris, "iris-4")["refresh_token"]}
    t.call("POST /v1/interface-auth/revoke", probe=False, expect=401, body={**again, "client_secret": tomato.token})
    t.call("POST /v1/interface-auth/revoke", body=again)
    t.check(not active(t, potato, again["refresh_token"])["active"], "its backend signs out")
    flow = t.call("POST /v1/interface-auth/flows", iris, body={
        "interface_id": "potato", "redirect_uri": "https://potato.example/callback", "state": "s1", **PROOF_KEY})
    no = t.call("POST /v1/interface-auth/flows/{flow}/decision", iris, flow=flow["flow_id"], body={"approve": False})
    t.check(query(no["redirect_to"])["error"] == "access_denied", "the Carbon says no")


@story("A verified Interface signs somebody up on its own pages")
def own_pages(t):
    ines = t.carbon("ines")
    allow(ines)
    onion = interface(t, "onion", kind="verified")
    who = {"interface_id": "onion", "interface_origin": "https://onion.example"}
    start = {**who, "redirect_uri": "https://onion.example/callback", "state": "s1", **PROOF_KEY}
    t.call("POST /v1/verified-interface-auth/start", onion.stranger, body=start, probe=False, expect=401)
    capability = t.call("POST /v1/verified-interface-auth/start", onion, body=start)["capability"]
    act = lambda action, payload=None, by=onion, **more: t.call(
        "POST /v1/verified-interface-auth/action", by, body={**who, "capability": capability, "action": action, "payload": payload or {}}, **more)
    email = "jana@example.test"
    act("email", {"email": email}, by=onion.stranger, probe=False, expect=401)
    t.check(act("email", {"email": email})["flow"]["step"] == "verify_code", "a code was sent")
    t.check(act("verify", {"code": t.code(email)})["flow"]["step"] == "signup", "a new address signs up")
    done = act("signup", {"display_name": "Jana", "id": "c:jana", "timezone": "Asia/Kolkata", "dob": "1990-01-02"})
    t.check(done["flow"]["step"] == "complete" and not done["flow"].get("redirect_to"), "signed up", done)
    t.check([a["app_id"] for a in act("review")["review"]["apps"]] == ["notes-api"], "what the Carbon agrees to")
    back = query(act("decision", {"approve": True})["redirect_to"])
    got = exchange(t, onion, back["code"], "jana-1")
    t.check(got["account"]["id"] == "c:jana", "the backend gets the session")


@story("An Interface's backend registers an account")
def registration(t):
    beet = interface(t, "beet", app_ids=["notes-api", ACCOUNT])
    call, email = "POST /v1/interface-accounts/{interface_id}/registrations", "karl@example.test"
    made = t.call(call, beet, interface_id="beet", key="karl-1", body={
        "email": email, "id": "c:karl", "display_name": "Karl", "timezone": "Asia/Kolkata", "dob": "1990-01-02"})
    finish = dict(interface_id="beet", id=made["registration_id"], key="karl-2", body={"code": t.code(email)})
    account = t.call(f"{call}/{{id}}/complete", beet, **finish)["account"]
    t.check(account["id"] == "c:karl", "the account is there", account)
    t.check(t.call(f"{call}/{{id}}/complete", beet, **finish)["account"] == account, "the same request again gives the same answer")


def manager(t, person):
    """This Carbon's token with which the Interface `beet` may change the account and its Silicons."""
    beet = interface(t, "beet", app_ids=["notes-api", ACCOUNT])
    if hasattr(person, "manages"):
        return person.manages
    got = sign_in(t, beet, person, f"manage-{person.id[2:]}", {ACCOUNT: ["email", "dob", "timezone", "account_profile.write", "silicons.manage"]})
    person.manages = Token(got["apps"][ACCOUNT]["access_token"], knows=person.knows)
    return person.manages


@story("A Carbon's profile through an Interface")
def profile(t):
    iris, me = t.carbon("iris"), "/v1/interface-accounts/me"
    token = manager(t, iris)
    token.stranger = manager(t, t.carbon("eve"))
    seen = t.call(f"GET {me}", token)
    t.check(seen["uuid"] == iris.uuid and seen["email"] == iris.email and "phone" not in seen, "what the Carbon shared", list(seen))
    t.call(f"PATCH {me}", token, key="iris-name", body={"display_name": "Iris B.", "timezone": "Europe/London", "dob": "1990-01-03"})
    t.call(f"POST {me}/photo", token, key="iris-photo", data=png(), kind="image/png")
    t.call(f"POST {me}/id", token, key="iris-id", body={"id": "c:iris-b"})
    now = t.call("GET /v1/me", iris, probe=False)
    t.check((now["display_name"], now["id"], now["timezone"]) == ("Iris B.", "c:iris-b", "Europe/London"), "the Carbon has it all", now)
    t.call(f"POST {me}/id", token, key="iris-id-back", body={"id": iris.id})
    plain = sign_in(t, interface(t, "beet"), iris, "iris-reads")["apps"][ACCOUNT]["access_token"]
    t.call(f"PATCH {me}", Token(plain), key="iris-no", body={"display_name": "No"}, probe=False, expect=403)
    t.call(f"GET {me}", iris.token, probe=False, expect=(401, 403))


@story("A Carbon's Silicons through an Interface")
def silicons(t):
    iris, mine = t.carbon("iris"), "/v1/interface-accounts/me/silicons"
    token = manager(t, iris)
    token.stranger = manager(t, t.carbon("eve"))
    made = t.call(f"POST {mine}", token, key="iris-si", body={"id": "si:fern", "display_name": "Fern"})
    uuid = made["silicon"]["uuid"]
    token.knows = (uuid, "si:fern")
    t.check([s["uuid"] for s in t.call(f"GET {mine}", token)["items"]] == [uuid], "it is listed")
    t.check(t.call(f"GET {mine}/{{uuid}}", token, uuid=uuid)["custodian"]["uuid"] == iris.uuid, "it belongs to the Carbon")
    with loose(t, f"PATCH {mine}/{{uuid}}", empty_list=True):
        t.check(t.call(f"PATCH {mine}/{{uuid}}", token, uuid=uuid, body={"display_name": "Fern II"})["display_name"] == "Fern II", "the new name")
    login = lambda stk, **more: t.call("POST /v1/silicons/login", body={"id": "si:fern", "stk": stk}, probe=False, **more)
    login(made["stk"])
    with loose(t, f"POST {mine}/{{uuid}}/stk", empty_list=True):
        new = t.call(f"POST {mine}/{{uuid}}/stk", token, uuid=uuid, body={})["stk"]
    login(made["stk"], expect=401)
    login(new)
    t.call(f"DELETE {mine}/{{uuid}}", token, uuid=uuid, body={"confirm": "si:fern"})
    login(new, expect=(401, 403))
