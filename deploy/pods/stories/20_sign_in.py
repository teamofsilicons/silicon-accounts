"""The hosted sign-in, sign-in on a device and on the command line, sessions, and OAuth."""

import time
import urllib.parse

from _pictures import png
from api_test import REDIRECT, SITE, Browser, Token, story


def query(url):
    return {k: v[0] for k, v in urllib.parse.parse_qs(urllib.parse.urlparse(url).query).items()}


@story("A new Carbon signs up by email, with a photo, a phone number and a review")
def sign_up(t):
    eve = t.carbon("eve")
    shop = t.app("shop", signin_defaults={
        "redirect_uris": [REDIRECT],
        "methods": {"email": True, "phone": True},
        "required_fields": ["email", "dob"],
        "optional_fields": ["phone", "timezone"],
        "flow": {"review": True, "steps": [
            {"id": "contact", "fields": ["email", "phone"], "title": "How can we reach you?"},
            {"id": "about-you", "fields": ["dob", "timezone"]},
        ]},
    })
    b = Browser(stranger=eve)
    flow = t.call("POST /v1/flows", b, body={"app_id": "shop", "redirect_uri": REDIRECT, "state": "s1"})["flow"]
    step = lambda name, body=None, **more: t.call(f"POST /v1/flows/{{id}}/{name}", b, id=flow["id"], body=body, **more)["flow"]
    t.check(t.call("GET /v1/flows/{id}", b, id=flow["id"])["flow"]["step"] == "choose_method", "the first step")
    email = "nina@example.test"
    t.check(step("email", {"email": email})["step"] == "verify_code", "a code was sent")
    step("resend")
    t.check(step("verify", {"code": t.code(email)})["step"] == "signup", "a new address signs up")
    t.call("POST /v1/flows/{id}/signup/photo", b, id=flow["id"], data=png(), kind="image/png")
    now = step("signup", {"display_name": "Nina", "id": "c:nina", "timezone": "Asia/Kolkata", "dob": "1990-01-02"})
    t.check(now["step"] == "details" and now["details"]["id"] == "contact", "the first page", now)

    def only_here(name, body):
        """The right request without the flow's browser, and from another one, changes nothing."""
        call, path = f"POST /v1/flows/{{id}}/{name}", {"id": flow["id"]}
        look = lambda: t.call("GET /v1/flows/{id}", b, probe=False, **path)["flow"]
        before = look()
        for who, how in ((Browser(), "without the flow's browser"), (eve, "from another browser")):
            r = t.send(call, who, path, None, body, None, None, None)
            t.refused(call, r, (401, 403, 404), how)
            t.hidden(look() == before, f"{call} {how} changed the flow")

    only_here("details/add", {"phone": "+14155550101"})
    step("details/add", {"phone": "+14155550101"})
    only_here("details/verify", {"code": t.code("+14155550101")})
    step("details/verify", {"code": t.code("+14155550101")})
    t.check(step("details/continue", {"share": ["phone"]})["details"]["id"] == "about-you", "the second page")
    t.check(step("details/back")["details"]["id"] == "contact", "back to the first page")
    step("details/continue", {"share": ["phone"]})
    t.check(step("details/continue", {"share": []})["step"] == "review", "the review")
    done = step("review", {"approve": True})
    t.check(done["step"] == "complete" and query(done["redirect_to"])["state"] == "s1", "back to the app", done)
    t.check(t.call("GET /v1/flows/{id}", b, id=flow["id"])["flow"]["step"] == "complete", "it stays finished")
    got = t.call("POST /v1/oauth/token", shop, probe=False, form={
        "grant_type": "authorization_code", "code": query(done["redirect_to"])["code"], "redirect_uri": REDIRECT})
    t.check(got["account"]["phone"] == "+14155550101", "the app gets the phone number the Carbon shared")
    t.check("timezone" not in got["account"], "and not the timezone, which was not shared", list(got["account"]))
    t.check(t.call("GET /v1/me", b, probe=False)["pfp_url"].startswith("http://accounts.test:8080/v1/photos/"), "the photo is set")


@story("A sign-in by text message, another account, and continue as the signed-in Carbon")
def by_phone(t):
    ada = t.carbon("ada")
    t.app("shop")
    b = Browser(stranger=t.carbon("eve"))
    flow = t.call("POST /v1/flows", b, body={"app_id": "shop", "redirect_uri": REDIRECT})["flow"]
    now = t.call("POST /v1/flows/{id}/phone", b, id=flow["id"], body={"phone": "4155550102", "country": "US"})["flow"]
    t.check(now["step"] == "verify_code", "a code was sent")
    t.call("POST /v1/flows/{id}/verify", b, id=flow["id"], body={"code": t.code("+14155550102")})
    now = t.call("POST /v1/flows/{id}/switch", b, id=flow["id"])["flow"]
    t.check(now["step"] == "choose_method", "not you? starts again")
    t.call("POST /v1/flows/{id}/email", b, id=flow["id"], body={"email": ada.email})
    wrong = "000000" if t.code(ada.email) != "000000" else "111111"
    t.call("POST /v1/flows/{id}/verify", b, id=flow["id"], body={"code": wrong}, expect=(400, 422))

    flow = t.call("POST /v1/flows", ada, body={"app_id": "notes-api", "redirect_uri": REDIRECT, "prompt": "select_account"})["flow"]
    t.check(flow["signed_in_as"]["uuid"] == ada.uuid, "the browser's Carbon is offered")
    t.call("POST /v1/flows/{id}/continue", ada, id=flow["id"])


@story("Sessions of a browser")
def sessions(t):
    ada = t.carbon("ada")
    b = Browser(stranger=t.carbon("eve"))
    b.knows = ada.knows
    t.flow(b, ada.email)
    t.check(t.call("GET /v1/session", b)["account"]["uuid"] == ada.uuid, "the browser is signed in")
    t.call("GET /v1/session/accounts", b)
    t.call("GET /v1/session/return", b, query={"to": "/privacy"})
    t.check(t.last.headers["Location"] == f"{SITE}/privacy", "the browser goes on to the page", t.last.headers["Location"])
    t.check(t.last.headers.get("Set-Cookie"), "and gets its cookies again")
    t.call("GET /v1/session/return", b, query={"to": "https://elsewhere.example.test/"}, probe=False)
    t.check(t.last.headers["Location"] == f"{SITE}/", "but never to another site", t.last.headers["Location"])
    t.call("POST /v1/session/accounts/switch", b, body={"account_uuid": ada.uuid}, mine=True)
    t.call("POST /v1/session/signout", b)
    t.call("GET /v1/session", b, expect=401)
    t.call("GET /v1/me", ada, probe=False)


@story("Sign-in on a device and on the command line")
def device(t):
    ada = t.carbon("ada")
    whoever = "whoever has the code on their screen signs the device in, as themselves"
    for answer in ("approve", "deny"):
        started = t.call("POST /v1/device/authorize", form={"client_id": "silicon-accounts", "client_label": "test"})
        poll = {"grant_type": "urn:ietf:params:oauth:grant-type:device_code", "device_code": started["device_code"],
                "client_id": "silicon-accounts"}
        t.call("POST /v1/oauth/token", form=poll, expect=400)
        t.call("GET /v1/device/{user_code}", ada, user_code=started["user_code"], open=whoever)
        t.call(f"POST /v1/device/{{user_code}}/{answer}", ada, user_code=started["user_code"], open=whoever)
        if answer == "approve":
            time.sleep(started["interval"])
            got = t.call("POST /v1/oauth/token", form=poll, probe=False)
            t.check(got["account"]["uuid"] == ada.uuid, "the device is signed in as the Carbon")
    started = t.call("POST /v1/cli/login/start", body={"email": ada.email})
    got = t.call("POST /v1/cli/login/verify", body={"challenge_id": started["challenge_id"], "code": t.code(ada.email)})
    t.check(got["account"]["uuid"] == ada.uuid, "signed in on the command line")


@story("An app's tokens: exchange, user info, refresh, check, end")
def oauth(t):
    ada, notes = t.carbon("ada"), t.app("notes-api")
    got = t.tokens(ada, notes)
    again = {"grant_type": "refresh_token", "refresh_token": got["refresh_token"]}
    got = t.call("POST /v1/oauth/token", notes, form=again, mine=True)
    mine = Token(got["access_token"], stranger=t.carbon("eve").token, knows=ada.knows)
    for method in ("GET", "POST"):
        t.check(t.call(f"{method} /v1/userinfo", mine)["sub"] == ada.uuid, "the account behind the token")
    check = {"token": got["access_token"]}
    t.check(t.call("POST /v1/oauth/introspect", notes, form=check)["active"], "the token is live")
    other = t.call("POST /v1/oauth/introspect", notes.stranger, form=check, probe=False)
    t.hidden(other == {"active": False}, "another app's check of the token")
    t.call("POST /v1/oauth/revoke", notes.stranger, form=check, probe=False, expect=(200, 400, 401, 403))
    still = t.send("GET /v1/userinfo", mine, {}, None, None, None, None, None)
    t.hidden(still.status == 200, "another app ends the sign-in")
    t.call("POST /v1/oauth/revoke", notes, form=check)
    t.check(not t.call("POST /v1/oauth/introspect", notes, form=check)["active"], "the token has ended")
    t.call("GET /v1/userinfo", mine, expect=401)
