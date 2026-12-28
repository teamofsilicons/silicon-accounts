"""Passkeys: adding one, signing in with it, and what is refused."""

from _keys import Passkey
from api_test import REDIRECT, SITE, Browser, story


def start(t, b):
    return t.call("POST /v1/flows", b, body={"app_id": "notes-api", "redirect_uri": REDIRECT}, probe=False)["flow"]["id"]


def sign_in(t, b, key, flow, expect=None):
    options = t.call("POST /v1/flows/{id}/passkey/options", b, id=flow)
    return t.call("POST /v1/flows/{id}/passkey", b, id=flow, body={"credential": key.get(options)}, expect=expect)


@story("A Carbon adds a passkey, signs in with it and removes it")
def passkey(t):
    pia = t.carbon("pia")
    key = Passkey(SITE)
    made = t.call("POST /v1/me/passkeys", pia, body={
        "credential": key.create(t.call("POST /v1/me/passkeys/options", pia)), "name": "Test"})
    listed = t.call("GET /v1/me/passkeys", pia)["items"]
    t.check([(p["id"], p["name"]) for p in listed] == [(made["id"], "Test")], "it is listed", listed)

    b = Browser(stranger=t.carbon("eve"))
    flow = start(t, b)
    options = t.call("POST /v1/flows/{id}/passkey/options", b, id=flow)
    answer = {"credential": key.get(options)}
    now = t.call("POST /v1/flows/{id}/passkey", b, id=flow, body=answer)["flow"]
    t.check(now["signed_in_as"]["uuid"] == pia.uuid, "signed in", now)
    t.check(t.call("GET /v1/me", b, probe=False)["uuid"] == pia.uuid, "the browser has a session")

    other = Browser()
    t.call("POST /v1/flows/{id}/passkey", other, id=start(t, other), body=answer, probe=False, expect=(400, 401, 403, 409, 422))
    elsewhere = Passkey("https://accounts.example")
    elsewhere.id, elsewhere.key, elsewhere.count = key.id, key.key, key.count
    sign_in(t, other, elsewhere, start(t, other), expect=(400, 401, 403, 422))
    sign_in(t, other, Passkey(SITE), start(t, other), expect=(400, 401, 403, 404, 422))
    t.hidden(not any("session" in name for name in other.cookies), "a session after a refused passkey")

    renamed = t.call("PATCH /v1/me/passkeys/{id}", pia, id=made["id"], body={"name": "Laptop"})
    t.check(renamed["name"] == "Laptop", "the new name")
    t.call("DELETE /v1/me/passkeys/{id}", pia, id=made["id"])
    t.check(t.call("GET /v1/me/passkeys", pia)["items"] == [], "it is gone")
    key.count += 1
    sign_in(t, other, key, start(t, other), expect=(400, 401, 403, 404, 422))
