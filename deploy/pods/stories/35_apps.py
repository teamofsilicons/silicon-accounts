"""Apps: registration by Silicon Apps, the sign-in setup, users, imports, webhooks and event streams."""

import hashlib
import hmac
import os
import time

from api_test import REDIRECT, Service, story
from two_copies import Stream


def lab(t):
    """An app that belongs to Ada."""
    return t.app("lab", owner=t.carbon("ada"))


@story("Silicon Apps registers an app and sends mail through Accounts")
def silicon_apps(t):
    ada = t.carbon("ada")
    lab(t)
    service = Service(os.environ["ACCOUNTS_INTERNAL_TOKEN"])
    app = {"app_id": "lab", "name": "Laboratory", "owner_uuid": ada.uuid}
    done = t.call("POST /v1/internal/apps/sync", service, body={"apps": [app]}, mine=True)["apps"][0]
    t.check(done["app_id"] == "lab" and "name" in done["changed"], "the new name", done)
    listed = t.call("GET /v1/internal/apps", service, mine=True)["apps"]
    t.check("lab" in [a["app_id"] for a in listed], "the app is listed")
    invite = {"kind": "mail.invite", "body": {"to": "friend@example.test", "app_id": "lab"}}
    t.call("POST /v1/internal/apps/mail", service, body=invite, key="invite-1", mine=True)
    t.call("POST /v1/internal/apps/mail", service, body=invite, key="invite-1")
    sent = t.call("GET /v1/dev/outbox", query={"to": "friend@example.test"})["items"]
    t.check(len(sent) == 1, "one mail for two requests with one key", len(sent))


@story("The owner reads and changes the app's sign-in setup")
def setup(t):
    ada, app = t.carbon("ada"), lab(t)
    t.check(t.call("GET /v1/apps/{app_id}/public", app_id="lab")["methods"], "what the sign-in page needs")
    t.check("lab" in [a["app_id"] for a in t.call("GET /v1/me/owned-apps", ada)["items"]], "the owner's list")
    version = t.call("GET /v1/apps/{app_id}", ada, app_id="lab")["config_version"]
    changed = t.call("PATCH /v1/apps/{app_id}/signin-config", app, app_id="lab", body={
        "optional_fields": ["timezone"], "device_flow": True, "expected_version": version})
    t.check(changed["signin_config"]["optional_fields"] == ["timezone"], "the change is there")
    t.call("PATCH /v1/apps/{app_id}/signin-config", app, app_id="lab", expect=409,
           body={"optional_fields": [], "expected_version": version})
    t.check(len(t.call("GET /v1/apps/{app_id}/signin-config/history", ada, app_id="lab")["items"]) >= 2, "its history")
    t.call("POST /v1/apps/{app_id}/account-verification-request", ada, app_id="lab", body={"reason": "Our own domain."})
    asked = t.call("GET /v1/apps/{app_id}/account-verification-request", ada, app_id="lab")["request"]
    t.check(asked["status"] == "pending", "the request waits")


@story("Users of an app, and an import with a table")
def users(t):
    bob, app = t.carbon("bob"), lab(t)
    t.tokens(bob, app)
    t.check(bob.uuid in [u["uuid"] for u in t.call("GET /v1/apps/{app_id}/users", app, app_id="lab")["items"]], "the user is listed")
    t.check(t.call("GET /v1/apps/{app_id}/users/{uuid}", app, app_id="lab", uuid=bob.uuid)["history"], "with the sign-in")
    table = "email,display_name\ntess@example.test,Tess\nbob@example.test,Bob\nnot an address,Nobody\n"
    job = t.call("POST /v1/apps/{app_id}/imports", app, app_id="lab", data=table.encode(), kind="text/csv")["job"]
    look = lambda: t.call("GET /v1/apps/{app_id}/imports/{job_id}", app, app_id="lab", job_id=job["id"])["job"]
    done = t.wait("the import", 60, lambda: (j := look())["status"] in ("completed", "failed") and j)
    t.check(done["status"] == "completed" and done["counts"]["created"] == 1, "one new, one known, one wrong", done["counts"])
    rows = t.call("GET /v1/apps/{app_id}/imports/{job_id}/rows", app, app_id="lab", job_id=job["id"])["items"]
    t.check([r["outcome"] for r in rows][2] == "error", "the wrong row says so", rows)
    t.check(t.call("GET /v1/apps/{app_id}/imports", app, app_id="lab")["items"][0]["id"] == job["id"], "it is listed")
    t.call("POST /v1/apps/{app_id}/imports", app, app_id="lab", body={
        "rows": [{"email": "uma@example.test"}], "options": {"dry_run": True}})


@story("An app's webhook: secret, delivery, signature, sending again")
def webhook(t):
    bob, app = t.carbon("bob"), lab(t)
    t.tokens(bob, app)
    t.neighbour("/lab", 200, {})
    secret = t.call("POST /v1/apps/{app_id}/webhook/generate-secret", app, app_id="lab")["secret"]
    kept = t.call("PUT /v1/apps/{app_id}/webhook", app, app_id="lab", body={"url": f"{t.hook_url}/lab", "preserve_secret": True})
    t.check(kept["secret"] is None, "the stored secret is kept")
    t.check(t.call("GET /v1/apps/{app_id}/webhook", app, app_id="lab")["secret_set"], "it has a secret")
    ping = t.call("POST /v1/apps/{app_id}/webhook/test", app, app_id="lab")
    got = t.wait("the ping arrives", 20, lambda: t.asked("/lab"))[-1]
    signed = f"{got['headers']['x-accounts-timestamp']}.{got['body']}".encode()
    right = "v1=" + hmac.new(secret.encode(), signed, hashlib.sha256).hexdigest()
    t.check(right in got["headers"]["x-accounts-signature"], "it is signed with the secret")
    t.check(ping["event_id"] in got["body"], "and is the ping we asked for")
    t.call("POST /v1/apps/{app_id}/webhook/rotate-secret", app, app_id="lab")
    t.call("PATCH /v1/me", bob, body={"display_name": "Bobby"}, probe=False)

    def update():
        items = t.call("GET /v1/apps/{app_id}/webhook/deliveries", app, app_id="lab")["items"]
        return next((d for d in items if d["type"] == "account.updated" and d["status"] == "delivered"), None)

    sent = t.wait("the new name arrives", 20, update)
    one = t.call("GET /v1/apps/{app_id}/webhook/deliveries/{delivery_id}", app, app_id="lab", delivery_id=sent["id"])
    t.check(one["payload"]["data"]["account"]["display_name"] == "Bobby", "what was sent")
    again = t.call("POST /v1/apps/{app_id}/webhook/replay", app, app_id="lab", body={"delivery_ids": [sent["id"]]})
    t.check(again["replayed"] == [sent["id"]], "it is sent again", again)
    t.wait("it arrives again", 20, lambda: len([a for a in t.asked("/lab") if sent["event_id"] in a["body"]]) == 2)
    t.call("DELETE /v1/apps/{app_id}/webhook", app, app_id="lab")


@story("Subscriptions, and an event stream")
def subscriptions(t):
    ada, app = t.carbon("ada"), lab(t)
    t.neighbour("/lab-two", 200, {})
    path = dict(app_id="lab")
    made = t.call("POST /v1/apps/{app_id}/subscriptions", app, **path, body={"delivery": "webhook", "url": f"{t.hook_url}/lab-two"})
    one = dict(path, subscription_id=made["id"])
    t.check(t.call("GET /v1/apps/{app_id}/subscriptions/{subscription_id}", ada, **one)["status"] == "active", "it is active")
    t.call("PATCH /v1/apps/{app_id}/subscriptions/{subscription_id}", app, **one, body={"updates": ["id_change"], "status": "active"})
    t.check(len(t.call("GET /v1/apps/{app_id}/subscriptions", app, **path)["items"]) == 1, "it is listed")
    t.call("POST /v1/apps/{app_id}/subscriptions/{subscription_id}/test", app, **one)
    t.wait("the ping arrives", 20, lambda: t.asked("/lab-two"))
    t.call("DELETE /v1/apps/{app_id}/subscriptions/{subscription_id}", app, **one)

    made = t.call("POST /v1/apps/{app_id}/subscriptions", app, **path, body={"delivery": "stream"})
    t.probe("GET /v1/events/stream", app, dict(path={}, query={"receiver": "main"}, body=None, form=None, data=None, kind=None))
    stream = Stream(t.copies[0], (app.id, app.secret))
    t.normal.add("GET /v1/events/stream")
    time.sleep(1)
    ping = t.call("POST /v1/apps/{app_id}/subscriptions/{subscription_id}/test", app, app_id="lab", subscription_id=made["id"])
    t.wait("the ping is on the stream", 10, lambda: any(ping["event_id"] in e.get("data", "") for _, e in stream.events))
    last = int(stream.happened("ping")[-1]["id"])
    t.call("POST /v1/events/ack", app, body={"receiver": "main", "id": last})
    t.call("DELETE /v1/apps/{app_id}/subscriptions/{subscription_id}", app, app_id="lab", subscription_id=made["id"])
    t.wait("the stream ends", 10, stream.closed.is_set)
    t.check("subscription_deleted" in stream.events[-1][1].get("data", ""), "and says why", stream.events[-1][1])


@story("Silicons and accounts have no webhooks any more")
def gone(t):
    ada = t.carbon("ada")
    silicon = t.call("POST /v1/me/silicons", ada, body={"id": "si:quiet", "display_name": "Quiet"}, probe=False)["silicon"]
    for call in [c for c in t.api.calls if "/webhook" in c and "/v1/me/" in c]:
        path = {"uuid": silicon["uuid"]} if "{uuid}" in call else {}
        if "{id}" in call:
            path["id"] = "00000000-0000-4000-8000-000000000000"
        t.call(call, ada, **path, body={"url": "https://hooks.example/x"} if t.api.takes_a_body(call) else None)
