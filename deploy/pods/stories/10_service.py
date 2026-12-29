"""What anybody can read, and the health of a copy."""

from api_test import story


@story("Health, version and discovery")
def discovery(t):
    t.check(t.call("GET /healthz") == b"ok", "healthz says ok")
    t.check(t.call("GET /health") == b"ok", "health says ok, and nothing else")
    t.check(t.call("GET /readyz") == {"database": "ok"}, "the database answers")
    t.call("GET /v1/meta")
    first = t.call("GET /openapi.json")
    t.check(first == t.call("GET /v1/openapi.json"), "both addresses of the API description say the same")
    t.call("GET /.well-known/agent.json")
    t.call("GET /v1/capabilities")
    found = t.call("GET /.well-known/openid-configuration")
    t.check(found["issuer"] == t.call("GET /.well-known/oauth-authorization-server")["issuer"], "one issuer")
    t.check(t.call("GET /.well-known/jwks.json")["keys"], "there is a signing key")
    t.call("GET /.well-known/spiffe-bundle.json")


@story("Analytics, for Silicon Observatory only")
def analytics(t):
    t.carbon("ada")
    seen = t.call("GET /v1/internal/analytics", t.app("observatory"), query={"hours": 2}, mine=True)
    t.check(seen["accounts"]["carbons"]["active"] >= 1, "the Carbons are counted", seen["accounts"])
    t.check(all(len(bars) == 24 for bars in seen["histogram"].values()), "one bar for every five minutes")


@story("A bug report")
def report(t):
    ada = t.carbon("ada")
    t.call("POST /v1/reports", ada.token, body={"message": "The button is blue."}, key="report-1")
    again = t.call("POST /v1/reports", ada.token, body={"message": "The button is blue."}, key="report-1")
    t.check(t.last.headers["Idempotent-Replayed"] == "true", "the same report again is answered, not saved", again)
