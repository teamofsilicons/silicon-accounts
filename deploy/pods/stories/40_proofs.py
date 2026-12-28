"""Proofs between apps: which account an app acts for, and which app is calling."""

from api_test import story


@story("A proof about an account: issue, check, refresh, end")
def user_proof(t):
    ada, notes, shop = t.carbon("ada"), t.app("notes-api"), t.app("shop")
    got = t.tokens(ada, notes)
    ask = {"subject_token": got["access_token"], "receiving_app": "shop", "scopes": ["read"]}
    proof = t.call("POST /v1/proofs/user-verification", notes, body=ask, mine=True)
    seen = t.call("POST /v1/proofs/verify", shop, body={"proof_token": proof["proof_token"]})
    t.check(seen["valid"] and seen["user"]["uuid"] == ada.uuid, "the receiving app sees whose proof it is", seen)
    other = t.call("POST /v1/proofs/verify", notes.stranger, body={"proof_token": proof["proof_token"]}, probe=False)
    t.hidden(other == {"valid": False, "expires_at": None}, "an app that isn't meant sees the proof")
    new = t.call("POST /v1/proofs/refresh", notes, body={"proof_refresh_token": proof["proof_refresh_token"]}, mine=True)
    t.check(new["proof_id"] == proof["proof_id"], "the same proof goes on")
    ada.knows = (*ada.knows, proof["proof_id"])
    t.check(proof["proof_id"] in [p["proof_id"] for p in t.call("GET /v1/me/proofs", ada)["items"]], "the Carbon sees it")
    t.call("DELETE /v1/me/proofs/{proof_id}", ada, proof_id=proof["proof_id"])
    ended = t.call("POST /v1/proofs/verify", shop, body={"proof_token": new["proof_token"]})
    t.check(not ended["valid"], "it ended")


@story("A proof of which app is calling")
def app_proof(t):
    ada = t.carbon("ada")
    lab, shop = t.app("lab", owner=ada), t.app("shop")
    proof = t.call("POST /v1/proofs/app-verification", lab, body={"receiving_app": "shop"})
    t.check(t.call("POST /v1/proofs/verify", shop, body={"proof_token": proof["proof_token"]})["valid"], "it is valid")
    t.call("POST /v1/proofs/revoke", lab, body={"proof_id": proof["proof_id"]}, mine=True)
    t.check(not t.call("POST /v1/proofs/verify", shop, body={"proof_token": proof["proof_token"]})["valid"], "it ended")
    second = t.call("POST /v1/apps/{app_id}/proofs/app-verification", ada, app_id="lab", body={"receiving_app": "shop"})
    t.check(len(t.call("GET /v1/apps/{app_id}/proofs", ada, app_id="lab")["items"]) >= 2, "both are listed")
    t.call("GET /v1/me/app-verifications", ada)
    history = t.call("GET /v1/apps/{app_id}/proofs/{proof_id}/history", ada, app_id="lab", proof_id=second["proof_id"])["items"]
    t.check(history, "what happened to it")
    t.call("DELETE /v1/apps/{app_id}/proofs/{proof_id}", ada, app_id="lab", proof_id=second["proof_id"])
