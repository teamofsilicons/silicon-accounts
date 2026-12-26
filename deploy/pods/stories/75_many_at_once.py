"""Many Silicons sign in at the same moment. Each check takes 19 MiB, and a copy has little memory."""

import importlib
from concurrent.futures import ThreadPoolExecutor

from api_test import Caller, story


@story("Forty Silicons sign in at once")
def at_once(t):
    orgs = importlib.import_module("50_organizations").service(t)
    silicons = []
    for n in range(40):
        made = t.call("POST /v1/internal/organizations/{org}/accounts", orgs, org="acme", key=f"many-{n}", probe=False,
                      body={"kind": "silicon", "handle": f"many-{n}"})
        silicons.append({"id": made["account"]["id"], "stk": made["stk"]})

    def sign_in(body):
        return t.send("POST /v1/silicons/login", Caller(), {}, None, body, None, None, None, None).status

    with ThreadPoolExecutor(40) as pool:
        got = list(pool.map(sign_in, silicons * 3))
    t.check(got == [200] * 120, "every one is signed in", got)
