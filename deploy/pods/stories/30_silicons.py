"""Silicons: made by a Carbon or by themselves, their keys, trusts, tokens and custodians."""

import base64
import subprocess

from _pictures import png
from api_test import Browser, Token, story


def silicon(t, name="scout"):
    """A Silicon of Ada's: (its view, its own sign-in)."""
    if name not in t.people:
        ada = t.carbon("ada")
        made = t.call("POST /v1/me/silicons", ada, body={"id": f"si:{name}", "display_name": name.title()}, key=f"new-{name}")
        got = t.call("POST /v1/silicons/login", body={"id": f"si:{name}", "stk": made["stk"], "client_label": "test"})
        stranger = t.call("POST /v1/me/silicons", ada.stranger, body={"id": f"si:not-{name}", "display_name": "Other"}, probe=False)
        other = t.call("POST /v1/silicons/login", body={"id": f"si:not-{name}", "stk": stranger["stk"]}, probe=False)
        uuid = made["silicon"]["uuid"]
        me = Token(got["access_token"], Token(other["access_token"]), knows=(uuid, f"si:{name}"))
        me.uuid, me.id, me.stk = uuid, f"si:{name}", made["stk"]
        t.people[name] = me
    return t.people[name]


@story("A Carbon makes a Silicon and changes it")
def make(t):
    ada, scout = t.carbon("ada"), silicon(t)
    ada.knows = (*ada.knows, scout.uuid, scout.id)
    t.check(scout.uuid in [s["uuid"] for s in t.call("GET /v1/me/silicons", ada)["items"]], "it is listed")
    t.check(t.call("GET /v1/me/silicons/{uuid}", ada, uuid=scout.uuid)["id"] == scout.id, "and can be read")
    t.call("PATCH /v1/me/silicons/{uuid}", ada, uuid=scout.uuid, body={"display_name": "Scout II"})
    t.call("POST /v1/me/silicons/{uuid}/photo", ada, uuid=scout.uuid, data=png(), kind="image/png")
    t.call("POST /v1/me/silicons/{uuid}/id", ada, uuid=scout.uuid, body={"id": "si:scout-two"})
    t.call("POST /v1/me/silicons/{uuid}/id", ada, uuid=scout.uuid, body={"id": scout.id}, probe=False)
    t.check(t.call("GET /v1/me", scout, probe=False)["display_name"] == "Scout II", "the Silicon sees it too")


@story("A Silicon's keys and outside trusts")
def keys(t):
    scout = silicon(t)
    pem = subprocess.run(["openssl", "genpkey", "-algorithm", "ed25519"], check=True, capture_output=True).stdout
    der = subprocess.run(["openssl", "pkey", "-pubout", "-outform", "DER"], input=pem, check=True, capture_output=True).stdout
    public = base64.urlsafe_b64encode(der[-32:]).decode().rstrip("=")
    key = t.call("POST /v1/silicons/{id}/keys", scout, id=scout.id, body={"public_key": public, "name": "test"})
    t.check(t.call("GET /v1/silicons/{id}/keys", scout, id=scout.id)["items"][0]["id"] == key["id"], "the key is listed")
    t.call("DELETE /v1/silicons/{id}/keys/{key_id}", scout, id=scout.id, key_id=key["id"])
    t.call("GET /v1/federation/providers")
    # GitHub's own public address is read here; nothing about us is sent.
    trust = t.call("POST /v1/silicons/{id}/federations", scout, id=scout.id, body={
        "issuer": "https://token.actions.githubusercontent.com",
        "conditions": {"repository": "example/example"}, "name": "test"})
    t.call("GET /v1/silicons/{id}/federations", scout, id=scout.id)
    t.call("DELETE /v1/silicons/{id}/federations/{federation_id}", scout, id=scout.id, federation_id=trust["id"])


@story("A Silicon's tokens for apps and outside services")
def tokens(t):
    ada, scout, notes = t.carbon("ada"), silicon(t), t.app("notes-api")
    t.call("PUT /v1/me/silicons/{uuid}/allowed-apps", ada, uuid=scout.uuid, body={"allowed_apps": ["notes-api"]})
    t.check(t.call("GET /v1/me/silicons/{uuid}/allowed-apps", ada, uuid=scout.uuid)["allowed_apps"] == ["notes-api"], "the list")
    t.app("shop")
    t.call("POST /v1/me/short-lived-tokens", scout, body={"app_id": "shop"}, expect=403)
    slt = lambda: t.call("POST /v1/me/short-lived-tokens", scout, body={"app_id": "notes-api"})["slt"]
    form = {"grant_type": "slt", "slt": slt()}
    t.call("POST /v1/oauth/token", notes.stranger, form=form, expect=400)
    # Another app had it, so it is used up for everybody.
    t.call("POST /v1/oauth/token", notes, form=form, expect=400)
    form = {"grant_type": "slt", "slt": slt()}
    got = t.call("POST /v1/oauth/token", notes, form=form)
    t.check(got["account"]["uuid"] == scout.uuid, "the Silicon is signed in to the app")
    t.call("POST /v1/oauth/token", notes, form=form, expect=400)
    t.check(t.call("GET /v1/me/silicons/{uuid}/apps", ada, uuid=scout.uuid)["items"], "its custodian sees the app")
    t.check(t.call("GET /v1/me/silicons/{uuid}/signins", ada, uuid=scout.uuid)["items"], "and the sign-in")
    t.call("DELETE /v1/me/silicons/{uuid}/apps/{app_id}", ada, uuid=scout.uuid, app_id="notes-api")
    t.call("GET /v1/userinfo", Token(got["access_token"]), expect=401)
    t.call("PUT /v1/silicons/{id}/identity-audiences", ada, id=scout.id, body={"audiences": ["sts.example.test"]})
    t.check(t.call("GET /v1/silicons/{id}/identity-audiences", scout, id=scout.id)["audiences"] == ["sts.example.test"], "the audience")
    token = t.call("POST /v1/me/identity-tokens", scout, body={"audience": "sts.example.test", "ttl_seconds": 300})
    t.check(token["subject"] == scout.uuid, "an identity token for the Silicon")


@story("Ting notifications of a Silicon")
def ting(t):
    scout = silicon(t)
    t.app("ting")
    t.neighbour("/v1/subscriptions", 200, {"id": "sub_test", "app_id": "silicon-accounts", "for": scout.uuid, "active": True})
    t.check(t.call("POST /v1/me/notifications/ting", scout)["enabled"], "Ting took it")
    asked = t.asked("/v1/subscriptions")
    t.check(asked and asked[-1]["headers"]["authorization"].startswith("Bearer "), "with a proof, not the Silicon's token")
    t.hidden(scout.token not in asked[-1]["headers"]["authorization"], "the Silicon's token goes to Ting")


@story("A Silicon makes its own account and its custodian decides")
def self_made(t):
    ada = t.carbon("ada")
    for name, answer in (("moth", "accept"), ("wasp", "decline")):
        made = t.call("POST /v1/silicons", body={"id": f"si:{name}", "display_name": name.title(), "custodian": ada.email})
        me = Token(made["request_token"], stranger=Token("sarq_" + "x" * 43))
        t.check(t.call("GET /v1/silicons/requests/{id}", me, id=made["request"]["id"])["status"] == "pending", "it waits")
        t.call("PUT /v1/silicons/requests/{id}/ting-session", me, id=made["request"]["id"], body={"session_id": "recv_" + "a1" * 16})
        waiting = t.call("GET /v1/me/custodian-requests", ada)["items"]
        request = next(r for r in waiting if r["silicon"]["uuid"] == made["silicon"]["uuid"])
        t.call(f"POST /v1/me/custodian-requests/{{id}}/{answer}", ada, id=request["id"])
        said = t.call("GET /v1/silicons/requests/{id}", me, id=made["request"]["id"])["status"]
        t.check(said == {"accept": "accepted", "decline": "declined"}[answer], "the Silicon hears the answer", said)


@story("A Silicon gets another custodian, a new STK, and is deleted")
def goodbye(t):
    ada, scout, bob = t.carbon("ada"), silicon(t), t.carbon("bob")
    t.call("POST /v1/me/silicons/{uuid}/transfer", ada, uuid=scout.uuid, body={"to": bob.id})
    t.call("DELETE /v1/me/silicons/{uuid}/transfer", ada, uuid=scout.uuid)
    old = scout.stk
    new = t.call("POST /v1/me/silicons/{uuid}/stk", ada, uuid=scout.uuid, body={})["stk"]
    t.call("GET /v1/me", scout, expect=401)
    t.call("POST /v1/silicons/login", body={"id": scout.id, "stk": old}, expect=401)
    t.call("POST /v1/silicons/login", body={"id": scout.id, "stk": new}, probe=False)
    t.call("DELETE /v1/me/silicons/{uuid}", ada, uuid=scout.uuid, body={"confirm": scout.id})
    t.call("GET /v1/me/silicons/{uuid}", ada, uuid=scout.uuid, expect=404)
    del t.people["scout"]
