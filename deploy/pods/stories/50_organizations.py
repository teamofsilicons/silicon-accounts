"""Silicon Organizations: work accounts and their policy, invitations, mail, and linked accounts.

The people here are nobody else's: a Carbon with a work account has to choose at every sign-in."""

import json
import os

from _loose import loose
from api_test import REDIRECT, SITE, Browser, Token, story

ORGANIZATIONS = os.environ.get("SILICON_ORGANIZATIONS_URL", "https://organizations.teamofsilicons.com")
BRIDGE = "/v1/internal/organizations/{org}"
# A work account has no email address of its own, so an app that asks for one can't be used with it.
NO_EMAIL = {"redirect_uris": [REDIRECT], "required_fields": []}


def service(t):
    """Silicon Organizations itself, with the organization `acme`."""
    if "silicon-organizations" not in t.apps:
        app = t.app("silicon-organizations")
        with loose(t, f"PUT {BRIDGE}", "logo_url", "version"):
            t.call(f"PUT {BRIDGE}", app, org="acme", body={"name": "Acme", "version": 1})
    return t.apps["silicon-organizations"]


def actor(t, who):
    """This Carbon's proof for Organizations: its access token of that app."""
    if not hasattr(who, "actor"):
        who.actor = t.tokens(who, service(t))["access_token"]
    return who.actor


def invite(t, id, handle, **target):
    return t.call(f"POST {BRIDGE}/invitations", service(t), org="acme", probe=False, body={
        "invite_id": id, "handle": handle, "return_to": f"{ORGANIZATIONS}/invites/{id}", **target})


def accept(t, id, handle, **proof):
    return t.call(f"POST {BRIDGE}/accounts", service(t), org="acme", key=f"accept-{id}", probe=False,
                  body={"kind": "carbon", "handle": handle, "invitation_id": id, **proof})


def guest(t, name):
    """Somebody whose only account is a work account, signed in with a browser and with a token."""
    if name not in t.people:
        b = Browser(stranger=t.carbon("eve"))
        b.email = f"{name}@work.example.test"
        ticket = invite(t, f"invite-{name}", name, email=b.email)["ticket"]
        sent = t.call("POST /v1/work-invitations/{ticket}/email-code", ticket=ticket, probe=False)
        proof = t.call("POST /v1/work-invitations/{ticket}/verify", ticket=ticket, probe=False, body={
            "challenge_id": sent["challenge_id"], "code": t.code(b.email), "display_name": name.title(), "dob": "1991-02-03"})
        account = accept(t, f"invite-{name}", name, invitation_proof=proof["invitation_proof"])["account"]
        b.uuid, b.id = account["uuid"], account["id"]
        t.flow(b, b.email)
        started = t.call("POST /v1/cli/login/start", body={"email": b.email}, probe=False)
        got = t.call("POST /v1/cli/login/verify", probe=False,
                     body={"challenge_id": started["challenge_id"], "code": t.code(b.email)})
        b.token = Token(got["access_token"], stranger=b.stranger.token)
        t.people[name] = b
    return t.people[name]


def founder(t):
    """Olga, who made the organization, and her work account."""
    olga = t.carbon("olga")
    if not hasattr(olga, "work"):
        call = f"POST {BRIDGE}/accounts"
        body = {"kind": "carbon", "handle": "olga", "actor_token": actor(t, olga),
                "initial_policy": {"version": 1, "mode": "everywhere"}}
        with loose(t, call, "invitation_id", "invitation_proof", "link_to_actor", "display_name", "timezone", "dob", "operation_id"):
            made = t.call(call, service(t), org="acme", key="founder", body=body)
        t.check(made == t.call(call, service(t), org="acme", key="founder", body=body), "the same request again makes nothing new")
        olga.work = made["account"]
    return olga


@story("An organization and the work account of its founder")
def organization(t):
    orgs, olga = service(t), founder(t)
    put = lambda expect=None, **body: t.call(f"PUT {BRIDGE}", orgs, org="acme", body=body, expect=expect)
    put(name="Another name", version=1, expect=409)
    put(name="Acme Works", version=2)
    asked = {"access_token": actor(t, olga)}
    t.check(t.call("POST /v1/internal/organizations/actor", orgs, body=asked, mine=True)["uuid"] == olga.uuid, "who the token belongs to")
    t.check(olga.work["id"] == "c:olga.acme" and olga.work["uuid"] != olga.uuid, "an account of its own", olga.work)
    work = t.call(f"GET {BRIDGE}/accounts/{{uuid}}", orgs, org="acme", uuid=olga.work["uuid"])
    t.check(work["org"]["name"] == "Acme Works", "the organization's new name is there")
    t.call(f"GET {BRIDGE}/accounts/{{uuid}}", orgs, org="acme", uuid=olga.uuid, expect=404)
    linked = t.call("POST /v1/internal/organizations/linked-accounts", orgs, body=asked, mine=True)
    t.check({a["uuid"] for a in linked["accounts"]} == {olga.uuid, work["uuid"]}, "both accounts of the founder")


@story("Switch to the work account, and choose between both at a sign-in")
def choose(t):
    olga, desk = founder(t), t.app("desk", signin_defaults=NO_EMAIL)
    work = olga.work["uuid"]
    got = t.call("POST /v1/me/linked-accounts/switch", olga.token, body={"account_uuid": work}, mine=True)
    t.check(t.call("GET /v1/me", Token(got["tokens"]["access_token"]), probe=False)["uuid"] == work, "signed in as the work account")
    flow = t.call("POST /v1/flows", olga, body={"app_id": "desk", "redirect_uri": REDIRECT, "state": "s1"}, probe=False)["flow"]
    t.check(flow["step"] == "select_account" and len(flow["accounts"]) == 2, "both are offered", flow)
    flow = t.call("POST /v1/flows/{id}/select-account", olga, id=flow["id"], body={"account_uuid": work})["flow"]
    olga.work_tokens = finish(t, olga, flow, desk)
    t.check(olga.work_tokens["account"]["uuid"] == work, "the app gets the work account")


def finish(t, who, flow, app):
    """Answers what a sign-in still asks, and gets the app's tokens."""
    for _ in range(8):
        if flow["step"] == "complete":
            break
        step, body = {"details": ("details/continue", {"share": []}), "review": ("review", {"approve": True})}[flow["step"]]
        flow = t.call(f"POST /v1/flows/{{id}}/{step}", who, id=flow["id"], body=body, probe=False)["flow"]
    code = flow["redirect_to"].split("code=")[1].split("&")[0]
    return t.call("POST /v1/oauth/token", app, probe=False,
                  form={"grant_type": "authorization_code", "code": code, "redirect_uri": REDIRECT})


@story("The organization decides which apps a work account may use")
def policy(t):
    orgs, olga, desk = service(t), founder(t), t.app("desk", signin_defaults=NO_EMAIL)
    if not hasattr(olga, "work_tokens"):
        choose(t)
    call, work = f"PUT {BRIDGE}/accounts/{{uuid}}/policy", olga.work["uuid"]
    said = t.call(call, orgs, org="acme", uuid=work, body={"version": 2, "mode": "only", "apps": ["notes-api"]})
    t.check("desk" in said["removed_apps"], "the app is no longer allowed", said)
    live = t.call("POST /v1/oauth/introspect", desk, form={"token": olga.work_tokens["access_token"]}, probe=False)
    t.check(live == {"active": False}, "its token ended at once")
    t.call(call, orgs, org="acme", uuid=work, body={"version": 1, "mode": "everywhere"}, expect=409)
    t.call(call, orgs, org="acme", uuid=work, body={"version": 3, "mode": "everywhere"})
    seen = t.call("GET /v1/internal/organizations/events", orgs, query={"after": 0, "limit": 100}, mine=True)
    kinds = {e["kind"] for e in seen["items"]}
    t.check({"account.work_created", "account.access_removed"} <= kinds, "both are in the organization's events", kinds)
    rest = t.call("GET /v1/internal/organizations/events", orgs, query={"after": seen["next_cursor"]})
    t.check(all(e["cursor"] > seen["next_cursor"] for e in rest["items"]), "the next page goes on after it")


@story("An invitation by email makes only a work account")
def by_email(t):
    orgs, email = service(t), "gita@work.example.test"
    call = f"POST {BRIDGE}/invitations"
    with loose(t, call, "account_uuid", "expires_at"):
        made = t.call(call, orgs, org="acme", key="invite-gita", body={
            "invite_id": "invite-gita", "handle": "gita", "email": email, "return_to": f"{ORGANIZATIONS}/invites/gita"})
    ticket = made["ticket"]
    seen = t.call("GET /v1/work-invitations/{ticket}", ticket=ticket)
    t.check(seen["handle"] == "gita" and not seen["needs_link"] and seen["email"] != email, "what the page shows", seen)
    sent = t.call("POST /v1/work-invitations/{ticket}/email-code", ticket=ticket)
    verify = "POST /v1/work-invitations/{ticket}/verify"
    with loose(t, verify, "timezone"):
        proof = t.call(verify, ticket=ticket, body={"challenge_id": sent["challenge_id"], "code": t.code(email),
                                                    "display_name": "Gita", "dob": "1991-02-03", "timezone": "Asia/Kolkata"})
    t.call(f"POST {BRIDGE}/accounts", orgs, org="acme", expect=401, body={
        "kind": "carbon", "handle": "gita", "invitation_id": "invite-gita", "invitation_proof": "sawp_example-only"})
    made = accept(t, "invite-gita", "gita", invitation_proof=proof["invitation_proof"])
    t.check(made["account"]["id"] == "c:gita.acme", "the work account", made["account"])
    got = t.call("POST /v1/oauth/token", orgs, form={"grant_type": "slt", "slt": made["slt"]}, probe=False)
    t.check(got["account"]["uuid"] == made["account"]["uuid"], "signed in to Organizations")
    t.call("GET /v1/work-invitations/{ticket}", ticket=ticket, expect=410)


@story("Invitations of somebody who already has an account")
def of_a_carbon(t):
    orgs, omar = service(t), t.carbon("omar")
    call = f"POST {BRIDGE}/invitations/{{id}}/{{action}}"
    act = lambda id, action, body, **more: t.call(call, orgs, org="acme", id=id, action=action, body=body, **more)
    as_omar = {"actor_token": actor(t, omar)}
    invite(t, "invite-no", "omar", account_uuid=omar.uuid)
    act("invite-no", "decline", {}, expect=403, probe=False)
    with loose(t, call, "invitation_proof", "proof_token", "notification"):
        t.check(act("invite-no", "decline", as_omar)["updated"], "he says no")
    act("invite-no", "check", as_omar, expect=410)

    invite(t, "invite-gone", "omar", email=omar.email)
    t.check(act("invite-gone", "resend", {})["updated"], "it is sent again")
    t.check(act("invite-gone", "cancel", {})["updated"], "it is taken back")

    ticket = invite(t, "invite-yes", "omar", account_uuid=omar.uuid)["ticket"]
    t.check(t.call("GET /v1/work-invitations/{ticket}", ticket=ticket)["needs_link"], "he has to sign in")
    t.call("POST /v1/work-invitations/{ticket}/email-code", ticket=ticket, expect=(403, 409))
    t.check(not act("invite-yes", "check", {"actor_token": actor(t, founder(t))})["can_accept"], "it is not for the founder")
    t.check(act("invite-yes", "check", as_omar)["can_accept"], "it is for him")
    t.neighbour("/v1/tings", 201, {})
    told = act("invite-yes", "notify", {"proof_token": "proof-example-only", "notification": {
        "type": "silicon-organizations.inviteSent", "key": "k1", "data": {}}}, key="notify-omar")
    ting = t.asked("/v1/tings")[-1]
    t.check(told["delivered"] == 1 and json.loads(ting["body"])["for"] == omar.uuid, "Ting tells him")
    t.check(ting["headers"]["authorization"] == "Bearer proof-example-only", "with the proof from Organizations")
    listed = t.call("POST /v1/internal/organizations/linked-accounts", orgs, body={"access_token": as_omar["actor_token"]})
    t.check(listed["invitation_ids"] == ["invite-yes"], "it waits for him", listed["invitation_ids"])
    accept(t, "invite-yes", "omar", **as_omar)
    t.check(len(t.call("GET /v1/me/linked-accounts", omar)["accounts"]) == 2, "both accounts are linked")


@story("What an organization does with its work accounts")
def actions(t):
    orgs, olga = service(t), founder(t)
    call = f"POST {BRIDGE}/accounts/{{uuid}}/{{action}}"
    act = lambda uuid, action, body, **more: t.call(call, orgs, org="acme", uuid=uuid, action=action, body=body, **more)
    made = t.call(f"POST {BRIDGE}/accounts", orgs, org="acme", key="robot", body={"kind": "silicon", "handle": "robot"})
    robot = made["account"]["uuid"]
    login = lambda id, stk, **more: t.call("POST /v1/silicons/login", body={"id": id, "stk": stk}, probe=False, **more)
    me = Token(login("si:robot.acme", made["stk"])["access_token"])
    with loose(t, call, "display_name", "timezone", "pfp_url", "target_id", "proof_token", "notification"):
        t.check(act(robot, "rename", {"handle": "helper"})["id"] == "si:helper.acme", "the new id")
    act(olga.work["uuid"], "rename", {"handle": "helper"}, expect=409)
    t.check(act(robot, "profile", {"display_name": "Helper", "timezone": "Asia/Kolkata"})["display_name"] == "Helper", "the new name")
    t.check(t.call("GET /v1/me", me, probe=False)["display_name"] == "Helper", "the Silicon sees it")
    new = act(robot, "stk", {}, key="new-stk")["stk"]
    t.call("GET /v1/me", me, expect=401)
    login("si:helper.acme", made["stk"], expect=401)
    me = Token(login("si:helper.acme", new)["access_token"])

    # A personal Silicon joins it when its custodian says yes.
    for name, answer in (("no-thanks", "decline"), ("own-robot", "accept")):
        own = t.call("POST /v1/me/silicons", olga.token, body={"id": f"si:{name}", "display_name": name}, probe=False)
        id = act(robot, "link-request", {"target_id": f"si:{name}"})["request_id"]
        waiting = t.call("GET /v1/me/linked-accounts/requests", olga.token)["items"]
        t.check([r["id"] for r in waiting] == [id], "the custodian is asked", waiting)
        t.call("POST /v1/me/linked-accounts/requests/{id}/{action}", olga.token, id=id, action=answer)
    linked = t.call("GET /v1/me/linked-accounts", me, probe=False)["accounts"]
    t.check({a["uuid"] for a in linked} == {robot, own["silicon"]["uuid"]}, "only the second one is linked", linked)

    t.neighbour("/v1/tings", 201, {})
    told = act(olga.work["uuid"], "notify-linked", {"proof_token": "proof-example-only", "notification": {
        "type": "silicon-organizations.roleChanged", "key": "k2", "data": {}}})
    ting = json.loads(t.asked("/v1/tings")[-1]["body"])
    t.check(told["delivered"] == 1 and ting["for"] == olga.uuid, "her personal account hears it too", ting)

    t.check(act(robot, "close", {})["ok"], "the account is closed")
    t.call("GET /v1/me", me, expect=401)
    login("si:helper.acme", new, expect=(401, 403))


@story("Mail to the people of an organization")
def mail(t):
    orgs, olga = service(t), founder(t)
    call = f"POST {BRIDGE}/mail"
    body = {"to_uuid": olga.work["uuid"], "subject": "Hello", "text_body": "You are an admin now."}
    with loose(t, call, "to_email", "to_uuid", "kind", empty_list=True):
        sent = t.call(call, orgs, org="acme", key="mail-1", body=body)
    t.check(sent["queued"] == 1 and len(sent["message_ids"]) == 1, "one mail, to her own address", sent)
    t.check(t.call(call, orgs, org="acme", key="mail-1", body=body) == sent, "the same request again sends nothing new")
    t.call(call, orgs, org="acme", body={**body, "to_uuid": t.carbon("eve").uuid}, expect=403)
    t.call(call, orgs, org="system", body={**body, "to_email": "somebody@example.test", "kind": "bug_report"}, expect=403)


@story("Somebody with only a work account gets a personal one and links another")
def personal(t):
    hana = guest(t, "hana")
    call = "POST /v1/me/personal-account"
    with loose(t, call, "display_name"):
        made = t.call(call, hana, key="home", body={"id": "c:hana-home", "display_name": "Hana"})
    linked = t.call("GET /v1/me/linked-accounts", hana)
    t.check(linked["main_uuid"] == made["uuid"], "the personal account is the main one", linked)
    t.call("POST /v1/me/personal-account", hana, body={"id": "c:hana-two"}, expect=409)
    ivan = guest(t, "ivan")
    linked = t.call("POST /v1/me/linked-accounts/link", hana.token, body={"target_access_token": ivan.token.token})
    t.check({hana.uuid, ivan.uuid, made["uuid"]} == {a["uuid"] for a in linked["accounts"]}, "all three belong together")


@story("Link another account by signing in to it")
def link(t):
    kim, lena = t.carbon("kim"), guest(t, "lena")
    id = t.call("POST /v1/me/linked-accounts/link/start", kim)["link_id"]
    done = {"link_id": id}
    t.call("POST /v1/me/linked-accounts/link/complete", kim, body=done, expect=409)
    flow = t.call("POST /v1/flows", kim, body={"app_id": "silicon-accounts", "redirect_uri": f"{SITE}/linked-accounts",
                                               "prompt": "login", "link_id": id})["flow"]
    t.call("POST /v1/flows/{id}/email", kim, id=flow["id"], body={"email": lena.email})
    flow = t.call("POST /v1/flows/{id}/verify", kim, id=flow["id"], body={"code": t.code(lena.email)})["flow"]
    t.check(flow["step"] == "complete" and flow["redirect_to"].endswith(f"linked={id}"), "back to the account site", flow)
    linked = t.call("POST /v1/me/linked-accounts/link/complete", kim, body=done, mine=True)
    t.check({a["uuid"] for a in linked["accounts"]} == {kim.uuid, lena.uuid}, "both are linked")
    t.check(t.call("GET /v1/me", kim, probe=False)["uuid"] == kim.uuid, "the browser is still the first Carbon")


@story("One organization neither sees nor changes the accounts of another")
def apart(t):
    orgs, olga = service(t), founder(t)
    work = olga.work["uuid"]
    t.call(f"PUT {BRIDGE}", orgs, org="other", body={"name": "Other", "version": 1})
    invite(t, "invite-acme", "paul", email="paul@work.example.test")
    refusals = [
        (f"GET {BRIDGE}/accounts/{{uuid}}", dict(uuid=work)),
        (f"PUT {BRIDGE}/accounts/{{uuid}}/policy", dict(uuid=work, body={"version": 99, "mode": "only"})),
        (f"POST {BRIDGE}/mail", dict(body={"to_uuid": work, "subject": "Hello", "text_body": "Hello."})),
        (f"POST {BRIDGE}/invitations/{{id}}/{{action}}", dict(id="invite-acme", action="check", body={})),
        *((f"POST {BRIDGE}/accounts/{{uuid}}/{{action}}", dict(uuid=work, action=action, body={
            "handle": "taken", "display_name": "Taken", "target_id": "si:own-robot", "proof_token": "proof-example-only",
            "notification": {"type": "silicon-organizations.roleChanged", "key": "k3"}}))
          for action in ("rename", "profile", "stk", "close", "link-request", "notify-linked")),
    ]
    for call, request in refusals:
        t.call(call, orgs, org="other", probe=False, expect=(403, 404, 410), **request)
    for action in ("cancel", "resend"):
        said = t.call(f"POST {BRIDGE}/invitations/{{id}}/{{action}}", orgs, org="other", id="invite-acme", action=action, body={})
        t.hidden(not said["updated"], f"another organization's {action} of an invitation")
    t.call(f"POST {BRIDGE}/accounts", orgs, org="other", expect=(401, 403, 404, 409, 410), body={
        "kind": "carbon", "handle": "paul", "invitation_id": "invite-acme", "actor_token": actor(t, olga)})
    t.check(t.call(f"GET {BRIDGE}/accounts/{{uuid}}", orgs, org="acme", uuid=work)["display_name"] == olga.work["display_name"],
            "nothing changed")


@story("A work account that is closed loses every sign-in at once")
def closed(t):
    orgs, shop, vera = service(t), t.app("shop"), guest(t, "vera")
    got = t.tokens(vera, shop)
    live = lambda: t.call("POST /v1/oauth/introspect", shop, form={"token": got["access_token"]}, probe=False)["active"]
    t.check(live() and t.call("GET /v1/me", vera, probe=False)["uuid"] == vera.uuid, "signed in before")
    t.call(f"POST {BRIDGE}/accounts/{{uuid}}/{{action}}", orgs, org="acme", uuid=vera.uuid, action="close", body={})
    for copy in t.copies:  # both copies, right away
        t.hidden(not live(), "an app's token of a closed work account")
        for who in (vera, vera.token, Token(got["access_token"])):
            path = "/v1/userinfo" if who not in (vera, vera.token) else "/v1/me"
            t.hidden(t.send(f"GET {path}", who, {}, None, None, None, None, None, None).status == 401, f"a closed work account at {path}")
    refresh = {"grant_type": "refresh_token", "refresh_token": got["refresh_token"]}
    t.call("POST /v1/oauth/token", shop, form=refresh, probe=False, expect=400)
    t.call(f"GET {BRIDGE}/accounts/{{uuid}}", orgs, org="acme", uuid=vera.uuid, expect=(200, 404))
    t.check(vera.uuid not in str(t.call("GET /v1/me/linked-accounts", founder(t), probe=False)), "nobody else is linked to it")
