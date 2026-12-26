"""One call for two questions: is this token live and who is it, and who are these accounts."""

import uuid

from api_test import story

LOOKUP = "POST /v1/accounts/lookup"


def alone(t, who, query):
    """What the call for one account says about this entry."""
    call, name = ("GET /v1/accounts/by-id/{id}", "id") if ":" in query else ("GET /v1/accounts/{uuid}", "uuid")
    said = t.call(call, who, **{name: query}, probe=False, expect=(200, 400, 404, 410, 422))
    return {"query": query, **({"error": said["error"]} if t.last.status >= 400 else {"account": said})}


@story("An app checks a token and gets the account with the same call")
def introspect(t):
    ada, shop = t.carbon("ada"), t.app("shop")
    token = t.tokens(ada, shop)["access_token"]
    ask = lambda who, **more: t.call("POST /v1/oauth/introspect", who, form={"token": token, **more}, probe=False)
    plain, full = ask(shop), ask(shop, include="account")
    t.check(plain["active"] and "account" not in plain, "without the field nothing is new")
    account = full.pop("account")
    t.check(full == plain, "the rest of the answer is the same")
    t.check({"account": account, "query": ada.uuid} == alone(t, shop, ada.uuid), "the account as the lookup shows it", account)
    t.hidden(ask(shop.stranger, include="account") == {"active": False}, "another app's token, with its account")
    t.call("POST /v1/oauth/revoke", shop, form={"token": token}, probe=False)
    t.check(ask(shop, include="account") == {"active": False}, "an ended one says nothing more")


@story("Look up many accounts at once")
def lookup(t):
    ada, eve, shop = t.carbon("ada"), t.carbon("eve"), t.app("shop")
    asked = [ada.uuid, eve.id, str(uuid.uuid4()), "c:nobody-has-this", "not-a-uuid", "c:", ada.id, ada.uuid]
    for who in (shop, ada, eve.token):
        items = t.call(LOOKUP, who, body={"accounts": asked}, probe=who is shop)["items"]
        single = {query: alone(t, who, query) for query in asked}
        for got, query in zip(items, asked, strict=True):
            t.check(got == single[query], f"{query.split(':')[0]}: the same answer as alone", (got, single[query]))
    t.check(len(t.call(LOOKUP, shop, body={"accounts": [ada.uuid] * 100})["items"]) == 100, "a hundred at once")
    for wrong in ([], [ada.uuid] * 101, [1], "c:ada"):
        t.call(LOOKUP, shop, body={"accounts": wrong}, expect=(400, 422))
