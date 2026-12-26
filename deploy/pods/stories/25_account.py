"""A Carbon's own account: profile, photo, id, email addresses, phone numbers, apps, history, deletion."""

from _pictures import png
from api_test import Browser, Token, story

PROFILE = "anybody signed in may see the public side of an account"


@story("Profile and photo")
def profile(t):
    ada = t.carbon("ada")
    t.check(t.call("GET /v1/me", ada.token)["id"] == ada.id, "the token's own account")
    me = t.call("PATCH /v1/me", ada, body={"display_name": "Ada L.", "timezone": "Europe/London", "dob": "1990-01-03"})
    t.check(me["display_name"] == "Ada L.", "the new name is there")
    # Browsers in India still send this old name, and Debian 13 has no file for it.
    for zone in ("Asia/Calcutta", "Asia/Kolkata"):
        t.check(t.call("PATCH /v1/me", ada, body={"timezone": zone})["timezone"] == zone, f"the time zone {zone}")
    photo = t.call("POST /v1/me/photo", ada, data=png(), kind="image/png")["photo"]
    t.check(t.call("GET /v1/photos/{id}", id=photo["id"])[:4] == b"\x89PNG", "anybody can load the photo")
    t.call("DELETE /v1/me/photo", ada)
    for bad, kind in ((b"not a picture", "image/png"), (b"<svg/>", "image/svg+xml")):
        t.call("POST /v1/me/photo", ada, data=bad, kind=kind, expect=(400, 415, 422))


@story("Look up accounts and ids")
def look_up(t):
    ada, notes = t.carbon("ada"), t.app("notes-api")
    t.check(t.call("GET /v1/accounts/{uuid}", ada.token, uuid=ada.uuid, open=PROFILE)["id"] == ada.id, "found by uuid")
    found = t.call("GET /v1/accounts/by-id/{id}", notes, id=ada.id, open=PROFILE)
    t.check(found["uuid"] == ada.uuid and "email" not in found, "found by id, without contact details")
    t.check(t.call("GET /v1/ids/available", query={"id": "c:nobody-yet"})["available"], "a free id")
    t.check(not t.call("GET /v1/ids/available", query={"id": ada.id})["available"], "a taken id")
    directory = t.app("directory-app")
    t.tokens(ada, directory)
    t.call("GET /v1/accounts/{uuid}/silicons", directory, uuid=ada.uuid)


@story("Email addresses and phone numbers")
def contacts(t):
    ada = t.carbon("ada")
    for kind, one, first, second in (
        ("emails", "email", "ada-two@example.test", "ada-three@example.test"),
        ("phones", "phone", "+14155550111", "+14155550112"),
    ):
        for value in (first, second):
            sent = t.call(f"POST /v1/me/{kind}", ada, body={one: value})
            proof = {"challenge_id": sent["challenge_id"], "code": t.code(value)}
            t.call(f"POST /v1/me/{kind}/verify", ada, body=proof, mine=True)
        t.call(f"POST /v1/me/{kind}/{{{one}}}/primary", ada, **{one: second})
        listed = t.call(f"GET /v1/me/{kind}", ada)["items"]
        t.check(listed[0][one] == second and listed[0]["is_primary"], "the new primary comes first", listed)
        left = t.call(f"DELETE /v1/me/{kind}/{{{one}}}", ada, **{one: first})["items"]
        t.check(first not in [x[one] for x in left], "the address is gone")
        t.call(f"DELETE /v1/me/{kind}/{{{one}}}", ada, **{one: second}, expect=409)
    t.call("GET /v1/me/identities", ada)


@story("A new id")
def new_id(t):
    ada = t.carbon("ada")
    t.check(t.call("POST /v1/me/id", ada, body={"id": "c:ada-l"})["id"] == "c:ada-l", "the new id")
    again = t.call("GET /v1/ids/available", ada, query={"id": ada.id}, probe=False)
    t.check(again["reclaimable"], "the old id is kept for the Carbon", again)
    t.call("POST /v1/me/id", ada, body={"id": ada.id}, probe=False)


@story("Apps, sessions and history")
def apps_and_sessions(t):
    ada, notes = t.carbon("ada"), t.app("notes-api")
    got = t.tokens(ada, notes)
    t.check("notes-api" in [i["app"]["app_id"] for i in t.call("GET /v1/me/apps", ada)["items"]], "the app is listed")
    t.call("DELETE /v1/me/apps/{app_id}", ada, app_id="notes-api", open="everybody has their own list")
    t.call("GET /v1/userinfo", Token(got["access_token"]), expect=401)
    b = Browser(stranger=ada.stranger)
    t.flow(b, ada.email)
    listed = t.call("GET /v1/me/sessions", b)["items"]
    mine = next(s for s in listed if s["current"])
    t.call("DELETE /v1/me/sessions/{id}", ada, id=mine["id"])
    t.call("GET /v1/session", b, expect=401)
    history = t.call("GET /v1/me/history", ada, query={"limit": 2})
    t.check(len(history["items"]) == 2 and history["next_cursor"], "history comes in pages")
    after = t.call("GET /v1/me/history", ada, query={"limit": 2, "cursor": history["next_cursor"]})
    t.check(after["items"][0]["id"] != history["items"][0]["id"], "the next page goes on")


@story("Linked accounts of somebody who has none")
def linked(t):
    ada = t.carbon("ada")
    t.check(t.call("GET /v1/me/linked-accounts", ada)["main_uuid"] == ada.uuid, "only the account itself")
    t.check(t.call("GET /v1/me/linked-accounts/requests", ada)["items"] == [], "nobody asked")
    t.check("link_id=" in t.call("POST /v1/me/linked-accounts/link/start", ada)["authorize_url"], "a page to sign in at")


@story("Delete an account, and come back within ten days")
def delete(t):
    rob = t.carbon("rob")
    t.call("DELETE /v1/me", rob, body={"confirm": "c:somebody-else"}, expect=(400, 409, 422))
    look = lambda: [t.call("GET /v1/me", who, probe=False) for who in (rob, rob.stranger)]
    before = look()
    t.call("DELETE /v1/me", rob.stranger, body={"confirm": rob.id}, expect=422)
    t.call("DELETE /v1/me", Browser(), body={"confirm": rob.id}, expect=401)
    t.hidden(look() == before, "somebody else's request with Rob's id changed an account")
    t.call("DELETE /v1/me", rob, body={"confirm": rob.id})
    t.hidden(t.call("GET /v1/me", rob.stranger, probe=False) == before[1], "deleting Rob changed somebody else")
    t.call("GET /v1/me", rob, expect=401)
    t.call("GET /v1/me", rob.token, expect=401)
    b = Browser()
    t.flow(b, rob.email)
    t.check(t.call("GET /v1/me", b, probe=False)["uuid"] == rob.uuid, "the same account again")
