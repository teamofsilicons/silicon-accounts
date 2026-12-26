"""Silicon Cells: an author lets a cell sign people in to their app, without the app's secret."""

import base64
import hashlib
import importlib
import os
import uuid

from _loose import loose
from api_test import Token, story

LINK = "/v1/internal/cells/links/{cell}/{app}"


def cells(t):
    return t.app("silicon-cells")


def author(t):
    """Cora, who made the app `grove`, and her token of Silicon Cells."""
    cora = t.carbon("cora")
    t.app("grove", owner=cora)
    if not hasattr(cora, "author"):
        cora.author = t.tokens(cora, cells(t))["access_token"]
    return cora


def address(cell):
    return f"https://cell-{cell[:8]}.cells.example/auth/callback"


def link(t, cell, **more):
    cora = author(t)
    return t.call(f"PUT {LINK}", cells(t), cell=cell, app="grove", key=f"link-{cell}",
                  body={"actor_token": cora.author, "callback_uri": address(cell)}, **more)


def token(t, cell, key, expect=None, **grant):
    return t.call(f"POST {LINK}/token", cells(t), cell=cell, app="grove", key=key, body=grant, expect=expect)


def live(t, cell, access, **more):
    return t.call(f"POST {LINK}/introspect", cells(t), cell=cell, app="grove", body={"token": access}, **more)


def by_slt(t, cell, person, key):
    slt = t.call("POST /v1/me/short-lived-tokens", person.token, body={"app_id": "grove"}, probe=False)["slt"]
    return token(t, cell, key, grant_type="slt", slt=slt)


@story("Silicon Cells asks who an author is and what they made")
def who(t):
    cora = author(t)
    asked = {"access_token": cora.author}
    t.check(t.call("POST /v1/internal/cells/author", cells(t), body=asked, mine=True)["sub"] == cora.uuid, "the author")
    app = t.call("POST /v1/internal/cells/apps/{app}", cells(t), app="grove", body=asked)
    t.check(app["name"] == "Grove" and cora.uuid in [a["uuid"] for a in app["authors"]], "the app and its author", app)
    eve = t.tokens(t.carbon("eve"), cells(t))["access_token"]
    t.call("POST /v1/internal/cells/apps/{app}", cells(t), app="grove", body={"access_token": eve}, probe=False, expect=403)
    t.call(f"PUT {LINK}", cells(t), cell=str(uuid.uuid4()), app="grove", key="eve", probe=False, expect=403,
           body={"actor_token": eve, "callback_uri": "https://eve.cells.example/auth/callback"})


@story("Sign-ins through a cell stay in that cell")
def signins(t):
    # A new cell may have any uuid. The one the checks try as a wrong one is linked here itself.
    nobody = str(uuid.UUID(int=0))
    link(t, nobody)
    t.call(f"DELETE {LINK}", cells(t), cell=nobody, app="grove", probe=False)
    cell, other, dan = str(uuid.uuid4()), str(uuid.uuid4()), t.carbon("dan")
    made = link(t, cell)
    t.check(made["webhook_secret"].startswith("whsec_"), "the cell can check the app's webhooks")
    t.check(link(t, cell)["webhook_secret"] == made["webhook_secret"], "the same request again changes nothing")
    link(t, other)
    own = "https://grove.example/auth/callback"
    moved = {"base_callback_uri": address(cell), "custom_callback_uri": own, "generation": 1}
    t.call(f"PUT {LINK}/callback", cells(t), cell=cell, app="grove", key="domain-1", body=moved)
    t.call(f"PUT {LINK}/callback", cells(t), cell=cell, app="grove", key="domain-2", expect=409,
           body={**moved, "custom_callback_uri": None})

    got = by_slt(t, cell, dan, "dan-1")
    got = token(t, cell, "dan-2", grant_type="refresh_token", refresh_token=got["refresh_token"])
    with loose(t, f"POST {LINK}/introspect", paths=("cell",)):
        t.check(live(t, cell, got["access_token"])["account"]["sub"] == dan.uuid, "the Carbon is signed in through the cell")
    t.hidden(live(t, other, got["access_token"]) == {"active": False}, "a sign-in of another cell")
    token(t, other, "dan-3", grant_type="refresh_token", refresh_token=got["refresh_token"], expect=401)
    revoke = lambda cell: t.call(f"POST {LINK}/revoke", cells(t), cell=cell, app="grove", body={"token": got["access_token"]})
    with loose(t, f"POST {LINK}/revoke", paths=("cell", "app")):
        revoke(other)
    t.hidden(live(t, cell, got["access_token"])["active"], "another cell ends the sign-in")
    revoke(cell)
    t.check(live(t, cell, got["access_token"]) == {"active": False}, "its own cell ends it")
    t.call("GET /v1/userinfo", Token(got["access_token"]), probe=False, expect=401)

    # In a browser: the app's sign-in page sends the code to the cell's own address.
    verifier = base64.urlsafe_b64encode(os.urandom(48)).decode()
    challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
    flow = browser_flow(t, dan, own, challenge)
    code = flow["redirect_to"].split("code=")[1].split("&")[0]
    got = token(t, cell, "dan-4", grant_type="authorization_code", code=code, redirect_uri=own, code_verifier=verifier)
    t.check(live(t, cell, got["access_token"])["active"], "signed in with the browser")
    with loose(t, f"DELETE {LINK}", paths=("cell", "app")):
        t.call(f"DELETE {LINK}", cells(t), cell=cell, app="grove")
    t.hidden(not live(t, cell, got["access_token"])["active"], "a sign-in of a cell that was taken off")
    t.call("GET /v1/userinfo", Token(got["access_token"]), probe=False, expect=401)


def browser_flow(t, who, redirect, challenge):
    flow = t.call("POST /v1/flows", who, probe=False, body={
        "app_id": "grove", "redirect_uri": redirect, "state": "s1", "code_challenge": challenge, "code_challenge_method": "S256"})["flow"]
    for _ in range(8):
        if flow["step"] == "complete":
            break
        step, body = {"choose_method": ("continue", None), "details": ("details/continue", {"share": []}),
                      "review": ("review", {"approve": True})}[flow["step"]]
        flow = t.call(f"POST /v1/flows/{{id}}/{step}", who, id=flow["id"], body=body, probe=False)["flow"]
    return flow


@story("An Interface that runs in a cell")
def broker(t):
    interfaces = importlib.import_module("60_interfaces")
    ines = t.carbon("ines")
    interfaces.interface(t, "leek")
    callback = "https://leek.cells.example/interface-auth/callback"
    t.call("POST /v1/internal/interfaces/sync", interfaces.registry(), key="leek-2", probe=False, body=interfaces.described(
        ines, "leek", revision=2, redirect_uris=["https://leek.example/callback", callback],
        cell_broker={"cell_id": "leek-cell", "callback_url": callback, "generation": 1}))
    call = "POST /v1/internal/cells/interfaces/{interface}/authorize"
    body = {"cell_id": "leek-cell", "callback_url": callback, "generation": 1,
            "origin": "https://leek.example", "redirect_uri": "https://leek.example/callback"}
    t.check(t.call(call, cells(t), interface="leek", body=body)["authorized"], "the cell may sign people in for it")
    t.call(call, cells(t), interface="leek", body={**body, "cell_id": "another-cell"}, expect=403)
    t.call(call, cells(t), interface="leek", body={**body, "origin": "https://evil.example"}, expect=403)
