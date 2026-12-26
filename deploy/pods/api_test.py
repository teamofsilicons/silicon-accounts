"""Every call of the API over HTTP, against two running copies of a finished image.

  deploy/pods/two-copies.sh IMAGE api        starts everything and runs this
  python3 deploy/pods/api_test.py --ports 8001,8002 [--only WORD]     against copies that already run

The list of calls comes from the running image's own /openapi.json, so a new call can't be forgotten:
a call that no story uses fails the test, unless NOT_YET names it. Those are printed as open.

HOW TO ADD STORIES

A file in deploy/pods/stories/ holds stories. They run in the order of the file names, then from top
to bottom, and share one server:

    from api_test import story

    @story("A Carbon renames itself")
    def rename(t):
        ada = t.carbon("ada")                     # signed up and signed in; the same one every time
        me = t.call("PATCH /v1/me", ada, body={"display_name": "Ada L."})
        t.check(me["display_name"] == "Ada L.", "the new name is there")

`t.call(call, who, ...)` takes the call as openapi.json writes it. Values for its path go in by name
(uuid=...), `query`, `body` (JSON), `form` and `data` (raw) as dictionaries or bytes, `key` is the
Idempotency-Key. It goes to the copies in turn, returns the parsed answer (`t.last` is the whole
response), and fails when the status isn't one that means success, when openapi.json doesn't list it,
or when the answer lacks a field openapi.json promises. `expect=409` asks for that status instead.

A call counts as tested once it succeeded. The first time, the same request first goes out in these
ways, and the real one after it shows that they changed nothing:

  - without sign-in. It must be refused.
  - with somebody else's sign-in, when the path names something or `mine=True` says that the body does.
    It must be refused with 401, 403 or 404. When anybody may do it, say why: `open="..."`.
    A GET without either must not show somebody else anything `who.knows`. When the answer to
    somebody else is a success that says nothing, ask in the story and use `t.hidden(...)`.
  - with wrong input: broken JSON, a wrong type for every field, every required field left out, a path
    and a query that can't be right, an unknown version. It must get a 4xx with our error form.

`probe=False` leaves these out, for a call that must not be made twice even when it is refused; then
say it in a comment.

Who: `t.carbon(name)` (a browser; `.token` is the same Carbon with a bearer token), `t.app(name)`,
`t.nobody`, `Token(...)`, `Service(...)`. Each knows its own `.stranger`.
`t.neighbour(path, status, body)` says what the stand-in for other services answers at a path;
`t.asked(path)` lists what it was asked.

The logs of this repository's checks are public. When a refusal is missing, the test says only how
many are missing and nothing else after it. Run it on your own computer for the details.
"""

import argparse
import base64
import http.client
import importlib
import json
import os
import pathlib
import random
import re
import sys
import time
import traceback
import urllib.parse
import uuid as uuids

sys.path.insert(0, str(pathlib.Path(__file__).parent))
sys.path.insert(0, str(pathlib.Path(__file__).parent / "stories"))
sys.modules.setdefault("api_test", sys.modules[__name__])

SITE = os.environ.get("ACCOUNTS_PUBLIC_URL", "http://localhost:8590")
REDIRECT = "https://notes.example/auth/callback"
PUBLIC_LOG = bool(os.environ.get("GITHUB_ACTIONS"))

# Calls that may still be without a story, and why. They are printed as open and get only the generated
# checks. Any other call without a story fails the run.
NOT_YET = {
    "POST /v1/flows/{id}/select-account": "Organizations: needs a work account",
    "POST /v1/me/linked-accounts/link": "Organizations: needs a work account",
    "POST /v1/me/linked-accounts/link/complete": "Organizations: needs a work account",
    "POST /v1/me/linked-accounts/switch": "Organizations: needs a work account",
    "POST /v1/me/linked-accounts/requests/{id}/{action}": "Organizations: needs a work Silicon",
    "POST /v1/me/personal-account": "Organizations: needs a work account",
    "GET /v1/work-invitations/{ticket}": "Organizations",
    "POST /v1/work-invitations/{ticket}/email-code": "Organizations",
    "POST /v1/work-invitations/{ticket}/verify": "Organizations",
    "POST /v1/internal/organizations/actor": "Organizations",
    "POST /v1/internal/organizations/linked-accounts": "Organizations",
    "GET /v1/internal/organizations/events": "Organizations",
    "PUT /v1/internal/organizations/{org}": "Organizations",
    "POST /v1/internal/organizations/{org}/accounts": "Organizations",
    "GET /v1/internal/organizations/{org}/accounts/{uuid}": "Organizations",
    "PUT /v1/internal/organizations/{org}/accounts/{uuid}/policy": "Organizations",
    "POST /v1/internal/organizations/{org}/accounts/{uuid}/{action}": "Organizations",
    "POST /v1/internal/organizations/{org}/invitations": "Organizations",
    "POST /v1/internal/organizations/{org}/invitations/{id}/{action}": "Organizations",
    "POST /v1/internal/organizations/{org}/mail": "Organizations",
    "GET /v1/interface-auth/{id}/info": "Interfaces",
    "POST /v1/interface-auth/flows": "Interfaces",
    "POST /v1/interface-auth/flows/{flow}/decision": "Interfaces",
    "POST /v1/interface-auth/token": "Interfaces",
    "POST /v1/interface-auth/revoke": "Interfaces",
    "POST /v1/interface-auth/introspect": "Interfaces",
    "POST /v1/verified-interface-auth/start": "Interfaces",
    "POST /v1/verified-interface-auth/action": "Interfaces",
    "GET /v1/me/interface-sessions": "Interfaces",
    "DELETE /v1/me/interface-sessions/{session}": "Interfaces",
    "DELETE /v1/me/interfaces/{id}": "Interfaces",
    "POST /v1/internal/interfaces/sync": "Interfaces",
    "POST /v1/internal/interfaces/sync/reconcile": "Interfaces",
    "POST /v1/internal/interfaces/sync/ack": "Interfaces",
    "GET /v1/internal/interfaces/eligibility/{uuid}": "Interfaces",
    "GET /v1/internal/interfaces/accounts/{id}": "Interfaces",
    "GET /v1/internal/interfaces/{id}/requests": "Interfaces",
    "POST /v1/internal/interfaces/{id}/requests": "Interfaces",
    "POST /v1/internal/cells/interfaces/{interface}/authorize": "Interfaces",
    "POST /v1/interface-accounts/{interface_id}/registrations": "Interfaces",
    "POST /v1/interface-accounts/{interface_id}/registrations/{id}/complete": "Interfaces",
    "GET /v1/interface-accounts/me": "Interfaces",
    "PATCH /v1/interface-accounts/me": "Interfaces",
    "POST /v1/interface-accounts/me/id": "Interfaces",
    "POST /v1/interface-accounts/me/photo": "Interfaces",
    "GET /v1/interface-accounts/me/silicons": "Interfaces",
    "POST /v1/interface-accounts/me/silicons": "Interfaces",
    "GET /v1/interface-accounts/me/silicons/{uuid}": "Interfaces",
    "PATCH /v1/interface-accounts/me/silicons/{uuid}": "Interfaces",
    "DELETE /v1/interface-accounts/me/silicons/{uuid}": "Interfaces",
    "POST /v1/interface-accounts/me/silicons/{uuid}/stk": "Interfaces",
    "POST /v1/internal/cells/author": "Cells",
    "POST /v1/internal/cells/interfaces/{interface}/authorize": "Cells",
    "POST /v1/internal/cells/apps/{app}": "Cells",
    "PUT /v1/internal/cells/links/{cell}/{app}": "Cells",
    "DELETE /v1/internal/cells/links/{cell}/{app}": "Cells",
    "PUT /v1/internal/cells/links/{cell}/{app}/callback": "Cells",
    "POST /v1/internal/cells/links/{cell}/{app}/token": "Cells",
    "POST /v1/internal/cells/links/{cell}/{app}/introspect": "Cells",
    "POST /v1/internal/cells/links/{cell}/{app}/revoke": "Cells",
    "POST /v1/flows/{id}/passkey/options": "passkeys",
    "POST /v1/flows/{id}/passkey": "passkeys",
    "GET /v1/me/passkeys": "passkeys",
    "POST /v1/me/passkeys": "passkeys",
    "POST /v1/me/passkeys/options": "passkeys",
    "PATCH /v1/me/passkeys/{id}": "passkeys",
    "DELETE /v1/me/passkeys/{id}": "passkeys",
    "POST /v1/flows/{id}/oauth/{provider}": "Google and Apple",
    "GET /v1/oauth/callback/{provider}": "Google and Apple",
    "POST /v1/oauth/callback/{provider}": "Google and Apple",
    "POST /v1/me/identities/{provider}": "Google and Apple",
    "DELETE /v1/me/identities/{provider}/{subject}": "Google and Apple",
}

STORIES = []


def story(title):
    def add(run):
        STORIES.append((title, run))
        return run

    return add


class Failed(Exception):
    pass


# ---------------------------------------------------------------- who calls


class Caller:
    """Nobody: a request without any sign-in."""

    knows = ()  # what only this one's own answers may contain

    def __init__(self):
        self.visitor = f"198.51.{random.randrange(256)}.{random.randrange(1, 255)}"
        self.stranger = None

    def headers(self):
        return {}

    def took(self, response):
        pass


class Token(Caller):
    """A bearer token of any kind."""

    def __init__(self, token, stranger=None, knows=()):
        super().__init__()
        self.token, self.stranger, self.knows = token, stranger, knows

    def headers(self):
        return {"Authorization": f"Bearer {self.token}"}


class Service(Token):
    """One of our own services with its internal token. The stranger has a wrong one."""

    def __init__(self, token):
        super().__init__(token, Token("wrong-" + os.urandom(24).hex()))


class App(Caller):
    def __init__(self, app_id, secret, stranger=None):
        super().__init__()
        self.id, self.secret, self.stranger = app_id, secret, stranger
        self.knows = (app_id,)

    def headers(self):
        pair = f"{self.id}:{self.secret}".encode()
        return {"Authorization": "Basic " + base64.b64encode(pair).decode()}


class Browser(Caller):
    """A browser at the account site: keeps cookies and sends the site's Origin."""

    def __init__(self, stranger=None):
        super().__init__()
        self.cookies, self.stranger = {}, stranger
        self.uuid = self.id = self.email = self.token = None

    def headers(self):
        cookies = "; ".join(f"{k}={v}" for k, v in self.cookies.items())
        return {"Origin": SITE, **({"Cookie": cookies} if cookies else {})}

    def took(self, response):
        for line in response.headers.get_all("Set-Cookie") or []:
            name, value = line.split(";", 1)[0].split("=", 1)
            if value:
                self.cookies[name] = value
            else:
                self.cookies.pop(name, None)


class SameWithoutSignIn(Caller):
    """The same browser or program, but without its cookies and its Authorization."""

    def __init__(self, who):
        self.visitor = who.visitor
        self.browser = isinstance(who, Browser)

    def headers(self):
        return {"Origin": SITE} if self.browser else {}


# ---------------------------------------------------------------- what openapi.json promises


class Api:
    def __init__(self, document):
        self.document = document
        self.calls = {}
        for path, item in document["paths"].items():
            for method, call in item.items():
                if method in ("get", "post", "put", "patch", "delete"):
                    shared = item.get("parameters", [])
                    self.calls[f"{method.upper()} {path}"] = {
                        **call,
                        "parameters": [self.at(p) for p in shared + call.get("parameters", [])],
                    }

    def at(self, x):
        while isinstance(x, dict) and "$ref" in x:
            found = self.document
            for part in x["$ref"].removeprefix("#/").split("/"):
                found = found[part.replace("~1", "/").replace("~0", "~")]
            x = found
        return x

    def parameters(self, call, where):
        return [p for p in self.calls[call]["parameters"] if p["in"] == where]

    def sign_in(self, call):
        """The ways to sign in for a call; empty when it needs none or takes one only if it is there."""
        ways = self.calls[call].get("security", self.document.get("security") or [])
        return [] if any(not w for w in ways) else ways

    def body(self, call, kind="application/json"):
        """What the call takes as its body, or None."""
        found = self.at(self.calls[call].get("requestBody") or {})
        content = found.get("content", {}).get(kind)
        return None if content is None else self.flat(content.get("schema", {}))

    def takes_a_body(self, call):
        return bool(self.at(self.calls[call].get("requestBody") or {}).get("content"))

    def flat(self, schema):
        """One schema with everything of its `allOf` in it."""
        schema = dict(self.at(schema))
        for part in schema.pop("allOf", []):
            part = self.flat(part)
            schema["properties"] = {**part.get("properties", {}), **schema.get("properties", {})}
            schema["required"] = [*part.get("required", []), *schema.get("required", [])]
            schema.setdefault("type", part.get("type"))
        return schema

    def types(self, schema):
        """Every JSON type a schema allows; an empty set when it allows anything."""
        schema = self.at(schema)
        if "type" in schema:
            return set([schema["type"]] if isinstance(schema["type"], str) else schema["type"])
        if "const" in schema or "enum" in schema:
            return {json_type(v) for v in schema.get("enum", [schema.get("const")])}
        found = set()
        for group in ("oneOf", "anyOf"):
            for part in schema.get(group, []):
                types = self.types(part)
                if not types:
                    return set()
                found |= types
        for part in schema.get("allOf", []):
            found |= self.types(part)
        return found

    def problems(self, schema, value, where="answer"):
        """What of a schema a value breaks: types, required fields, enums, lists and their items."""
        schema = self.at(schema)
        if schema is True or not schema:
            return []
        for part in schema.get("allOf", []):
            found = self.problems(part, value, where)
            if found:
                return found
        for group in ("oneOf", "anyOf"):
            if group in schema:
                tries = [self.problems(part, value, where) for part in schema[group]]
                if all(tries):
                    return min(tries, key=len)
        allowed = {schema["type"]} if isinstance(schema.get("type"), str) else set(schema.get("type", []))
        kind = json_type(value)
        if allowed and kind not in allowed and not (kind == "integer" and "number" in allowed):
            return [f"{where} is {kind}, not {' or '.join(sorted(allowed))}"]
        if "enum" in schema and value not in schema["enum"]:
            return [f"{where} is {value!r}, not one of {schema['enum']}"]
        if "const" in schema and value != schema["const"]:
            return [f"{where} is {value!r}, not {schema['const']!r}"]
        found = []
        if kind == "object":
            for name in schema.get("required", []):
                if name not in value:
                    found.append(f"{where}.{name} is missing")
            for name, part in schema.get("properties", {}).items():
                if name in value:
                    found += self.problems(part, value[name], f"{where}.{name}")
            extra = schema.get("additionalProperties")
            if isinstance(extra, dict):
                for name in value.keys() - schema.get("properties", {}).keys():
                    found += self.problems(extra, value[name], f"{where}.{name}")
        elif kind == "array" and "items" in schema:
            for i, item in enumerate(value):
                found += self.problems(schema["items"], item, f"{where}[{i}]")
        return found


def json_type(value):
    if value is None:
        return "null"
    if isinstance(value, bool):
        return "boolean"
    return {int: "integer", float: "number", str: "string", list: "array", dict: "object"}[type(value)]


# ---------------------------------------------------------------- the test


SECRET_NAMES = re.compile(r"secret|token|stk|code|assertion|credential|password|slt|cookie|ticket|key", re.I)
SECRET_WORDS = re.compile(r"\b(?:sa_\w{6,}|sarq_\w+|whsec_\w+|eyJ[\w.-]{20,}|[A-Za-z0-9_-]{40,})")


def without_secrets(value, name=""):
    if isinstance(value, dict):
        return {k: without_secrets(v, k) for k, v in value.items()}
    if isinstance(value, list):
        return [without_secrets(v, name) for v in value]
    if isinstance(value, str):
        if SECRET_NAMES.search(name) and not re.fullmatch(r"[a-z_]{1,60}", value):
            return "(left out)"
        return SECRET_WORDS.sub("(left out)", value)
    return value


def another(key):
    """A key of its own for a request that must fail. Without one, some calls look at nothing else."""
    return key and f"{key}-{os.urandom(6).hex()}"


class Test:
    def __init__(self, copies, hook=None):
        self.copies, self.hook, self.turn = copies, hook, 0
        # Where the copies reach the stand-in, which is also the webhook address of apps.
        self.hook_url = os.environ.get("HOOK_URL") or (hook and f"http://{hook.container}:8080")
        self.last = None
        self.api = Api(copies[0].call("GET", "/openapi.json").json)
        self.nobody = Caller()
        self.normal, self.open, self.probed = set(), {}, set()
        self.failures = []  # may be printed
        self.not_refused = 0  # only counted in a public log
        self.requests = 0
        self.people, self.apps = {}, {}
        self.now = ""

    # What a story says.

    def check(self, condition, what, detail=""):
        if not condition:
            raise Failed(f"{what}: not so. {without_secrets(detail) if detail else ''}")

    def say(self, *words):
        if not (PUBLIC_LOG and self.not_refused):
            print(*words, flush=True)

    # Sending.

    def send(self, call, who, path, query, body, form, data, kind, key=None, extra=None, visitor=None):
        method, template = call.split(" ", 1)
        address = re.sub(r"\{(\w+)\}", lambda m: urllib.parse.quote(str(path[m[1]]), safe="@+:"), template)
        if query:
            address += "?" + urllib.parse.urlencode(query)
        headers = {**who.headers(), **({"Idempotency-Key": key} if key else {}), **(extra or {})}
        if body is not None:
            data, headers["Content-Type"] = json.dumps(body).encode(), "application/json"
        elif form is not None:
            data, headers["Content-Type"] = urllib.parse.urlencode(form).encode(), "application/x-www-form-urlencoded"
        elif data is not None:
            headers["Content-Type"] = kind
        copy = self.copies[self.turn % len(self.copies)]
        self.turn += 1
        self.requests += 1
        headers["X-Forwarded-For"] = visitor or who.visitor
        connection = copy.connect()
        try:
            connection.request(method, address, data, headers)
            r = connection.getresponse()
            r.body = r.read()
        finally:
            connection.close()
        try:
            r.json = json.loads(r.body) if r.body else None
        except ValueError:
            r.json = None
        return r

    def call(self, call, who=None, *, query=None, body=None, form=None, data=None, kind=None, key=None,
             expect=None, mine=False, open=None, probe=True, **path):
        who = who or self.nobody
        if call not in self.api.calls:
            raise Failed(f"{call} is not in openapi.json")
        listed = self.api.calls[call]["responses"]
        good = [int(s) for s in listed if s[0] in "23"] or [int(s) for s in listed]
        wanted = good if expect is None else [expect] if isinstance(expect, int) else list(expect)
        request = dict(path=path, query=query, body=body, form=form, data=data, kind=kind)
        if probe and call not in self.probed and set(wanted) & set(good):
            self.probed.add(call)
            self.probe(call, who, request, mine, open, key)
        if open:
            self.open[call] = open
        r = self.last = self.send(call, who, key=key, **request)
        who.took(r)
        if r.status not in wanted:
            raise Failed(f"{call}: {r.status} instead of {wanted}: {self.words(r)}")
        self.promised(call, r)
        if r.status in good:
            self.normal.add(call)
        return r.json if r.json is not None else r.body

    def words(self, r):
        if r.json is not None:
            return json.dumps(without_secrets(r.json))[:700]
        return SECRET_WORDS.sub("(left out)", r.body[:300].decode(errors="replace"))

    def promised(self, call, r):
        """The status and the fields must be the ones openapi.json lists."""
        found = self.api.calls[call]["responses"].get(str(r.status))
        if found is None:
            self.failures.append(f"{call}: {r.status} is not in openapi.json: {self.words(r)}")
            return
        content = self.api.at(found).get("content", {})
        sent = (r.headers.get("Content-Type") or "").split(";")[0]
        if r.body and content and sent not in content and not any(k.endswith("/*") for k in content):
            self.failures.append(f"{call}: {r.status} is {sent}, openapi.json says {' or '.join(content)}")
        elif sent == "application/json" and sent in content:
            for problem in self.api.problems(content[sent].get("schema", {}), r.json)[:5]:
                self.failures.append(f"{call}: {r.status}: {problem}")

    # The three ways a request must fail.

    def probe(self, call, who, request, mine=False, open=None, key=None):
        ways = self.api.sign_in(call)
        if ways:
            r = self.send(call, SameWithoutSignIn(who), key=another(key), **request)
            self.refused(call, r, (400, 401, 403, 404, 410), "without sign-in")
            named = [p for p in request["path"] if p != "provider"]
            exists = any(s[0] in "23" for s in self.api.calls[call]["responses"])
            if who.stranger and exists and not open and (named or mine):
                r = self.send(call, who.stranger, key=another(key), **request)
                # OAuth says 400 invalid_grant for somebody else's code or token.
                oauth = (400,) if "/oauth/" in call else ()
                self.refused(call, r, (401, 403, 404, *oauth), "with somebody else's sign-in")
            elif who.stranger and exists and not open and call.startswith("GET "):
                r = self.send(call, who.stranger, key=another(key), **request)
                said = r.body.decode(errors="replace")
                if r.status < 400 and any(word and word in said for word in who.knows):
                    self.missing(call, r, "with somebody else's sign-in")
        self.wrong(call, who, request, key)

    def refused(self, call, r, statuses, how):
        if r.status not in statuses:
            self.missing(call, r, how)
        else:
            self.error_form(call, r, how)

    def hidden(self, condition, what):
        """Something somebody else must not see or change. Like a refusal, only counted in public."""
        if not condition:
            self.not_refused += 1
            if not PUBLIC_LOG:
                print(f"  NOT HIDDEN  {what}", flush=True)

    def missing(self, call, r, how):
        self.not_refused += 1
        if not PUBLIC_LOG:
            print(f"  NOT REFUSED  {call} {how}: {r.status} {self.words(r)}", flush=True)

    def error_form(self, call, r, how):
        """An error says what is wrong: ours as {"error": {code, message}}, OAuth's as RFC 6749 says."""
        error = r.json.get("error") if isinstance(r.json, dict) else None
        ours = isinstance(error, dict) and error.get("code") and error.get("message")
        oauth = isinstance(error, str) and r.json.get("error_description")
        if not ours and not oauth:
            self.failures.append(f"{call} {how}: {r.status} without a proper error: {self.words(r)}")
        elif str(r.status) not in self.api.calls[call]["responses"]:
            code = error["code"] if ours else error
            self.failures.append(f"{call} {how}: {r.status} {code} is not in openapi.json")

    def wrong(self, call, who, request, key=None):
        """Requests that can't be right. Each must get a 4xx."""

        def try_(how, extra=None, **change):
            # From another address each time, so that the limits per address don't answer.
            r = self.send(call, who, key=another(key), extra=extra, visitor=Caller().visitor,
                          **{**request, **change})
            if not 400 <= r.status < 500 or r.status == 429:
                self.failures.append(f"{call} {how}: {r.status}: {self.words(r)}")
            else:
                self.error_form(call, r, how)

        if any(p["name"] == "Accounts-Version" for p in self.api.parameters(call, "header")):
            try_("with an unknown version", {"Accounts-Version": "1999-01-01"})
        for p in self.api.parameters(call, "path"):
            if p["name"] in request["path"]:
                for bad in ("not%2Fone\x07", str(uuids.UUID(int=0))):
                    if bad != request["path"][p["name"]]:
                        try_(f"with a wrong {p['name']}", path={**request["path"], p["name"]: bad})
        for p in self.api.parameters(call, "query"):
            schema = self.api.at(p.get("schema", {}))
            types = self.api.types(schema)
            if types & {"integer", "number", "boolean"} and "string" not in types or "enum" in schema or p["name"] == "cursor":
                try_(f"with a wrong {p['name']}", query={**(request["query"] or {}), p["name"]: "wrong"})
        body = request["body"]
        if body is not None and self.api.body(call) is not None:
            schema = self.api.body(call)
            for how, data in (("with broken JSON", b'{"'), ("with a list as the body", b"[]")):
                if how == "with broken JSON" or "array" not in self.api.types(schema):
                    try_(how, body=None, data=data, kind="application/json")
            try_("with a body of an unknown kind", body=None, data=b"x", kind="text/x-wrong")
            if isinstance(body, dict):
                for name, part in schema.get("properties", {}).items():
                    types = self.api.types(part)
                    bad = next((v for v in ({"wrong": True}, ["wrong"], 7.5, "wrong") if types and json_type(v) not in types), None)
                    if bad is not None:
                        try_(f"with {name} of a wrong type", body={**body, name: bad})
                for name in schema.get("required", []):
                    if name in body:
                        try_(f"without {name}", body={k: v for k, v in body.items() if k != name})
        elif request["data"]:
            try_("with nothing in the body", data=b"")
        elif request["form"] and self.api.body(call, "application/x-www-form-urlencoded").get("required"):
            try_("with an empty form", form=None, data=b"", kind="application/x-www-form-urlencoded")

    def only_generated(self, call):
        """For a call without a story: no sign-in, and values that belong to nobody."""
        path = {p["name"]: str(uuids.uuid4()) for p in self.api.parameters(call, "path")}
        request = dict(path=path, query=None, body=None, form=None, data=None, kind=None)
        if self.api.body(call) is not None:
            request["body"] = {}
        elif self.api.takes_a_body(call):
            request.update(data=b"", kind=next(iter(self.api.at(self.api.calls[call]["requestBody"])["content"])))
        r = self.send(call, self.nobody, **request)
        if self.api.sign_in(call):
            self.refused(call, r, (400, 401, 403, 404, 410), "without sign-in")
        elif not 200 <= r.status < 500:
            self.failures.append(f"{call} with values that belong to nobody: {r.status}: {self.words(r)}")

    # People and apps.

    def code(self, address):
        """The newest code sent to an email address or phone number, from the development outbox."""
        items = self.call("GET /v1/dev/outbox", query={"limit": 1, "to": address}, probe=False)["items"]
        self.check(items, f"a code for {address} in the outbox")
        return items[0]["code"]

    def flow(self, browser, email, app="notes-api", redirect=REDIRECT, **more):
        """Starts a hosted sign-in for an email address and goes on until something is asked that
        isn't the code, the sign-up form, details or the review. Returns the finished flow."""
        flow = self.call("POST /v1/flows", browser, body={"app_id": app, "redirect_uri": redirect, "state": "s1", **more}, probe=False)["flow"]
        step = lambda name, body: self.call(f"POST /v1/flows/{{id}}/{name}", browser, id=flow["id"], body=body, probe=False)["flow"]
        flow = step("email", {"email": email})
        flow = step("verify", {"code": self.code(email)})
        for _ in range(8):
            if flow["step"] == "signup":
                name = email.split("@")[0]
                flow = step("signup", {"display_name": name.title(), "id": f"c:{name}", "timezone": "Asia/Kolkata", "dob": "1990-01-02"})
            elif flow["step"] == "details":
                flow = step("details/continue", {"share": []})
            elif flow["step"] == "review":
                flow = step("review", {"approve": True})
            else:
                break
        self.check(flow["step"] == "complete", "the sign-in finishes", flow)
        return flow

    def carbon(self, name):
        """A Carbon with this name: signed up through the hosted pages and signed in. `.token` is the
        same Carbon with a first-party bearer token. The stranger is another Carbon."""
        if name not in self.people:
            self.app("notes-api")
            b = self.people[name] = Browser()
            b.email = f"{name}@example.test"
            self.flow(b, b.email)
            me = self.call("GET /v1/me", b, probe=False)
            b.uuid, b.id = me["uuid"], me["id"]
            b.knows = (b.uuid, b.id, b.email)
            started = self.call("POST /v1/cli/login/start", b, body={"email": b.email}, probe=False)
            signed_in = self.call("POST /v1/cli/login/verify", b, probe=False,
                                  body={"challenge_id": started["challenge_id"], "code": self.code(b.email)})
            b.token = Token(signed_in["access_token"], knows=b.knows)
            b.token.refresh = signed_in.get("refresh_token")
            if name != "eve":
                eve = self.carbon("eve")
                b.stranger, b.token.stranger = eve, eve.token
        return self.people[name]

    def app(self, app_id, owner=None, **more):
        """An app, registered the way Silicon Apps does it. The stranger is another app."""
        if app_id not in self.apps:
            secret = "sa_app_" + os.urandom(24).hex()
            app = {
                "app_id": app_id,
                "name": app_id.title(),
                "owner_id": owner.id if owner else "c:apps-owner",
                "owner_email": owner.email if owner else "apps-owner@example.test",
                "secret": secret,
                "signin_defaults": {"redirect_uris": [REDIRECT], "required_fields": ["email"]},
                **more,
            }
            service = Service(os.environ["ACCOUNTS_INTERNAL_TOKEN"])
            self.call("POST /v1/internal/apps/sync", service, body={"apps": [app]}, probe=False)
            self.apps[app_id] = App(app_id, secret)
            if app_id != "stranger-app":
                self.apps[app_id].stranger = self.app("stranger-app")
        return self.apps[app_id]

    def tokens(self, who, app):
        """An app's tokens for a Carbon who is signed in to the site already."""
        flow = self.call("POST /v1/flows", who, body={"app_id": app.id, "redirect_uri": REDIRECT, "state": "s1"}, probe=False)["flow"]
        for _ in range(8):
            if flow["step"] == "complete":
                break
            step, body = {
                "choose_method": ("continue", None),
                "details": ("details/continue", {"share": []}),
                "review": ("review", {"approve": True}),
            }.get(flow["step"], (None, None))
            self.check(step, "a step a signed-in Carbon can take", flow)
            flow = self.call(f"POST /v1/flows/{{id}}/{step}", who, id=flow["id"], body=body, probe=False)["flow"]
        code = urllib.parse.parse_qs(urllib.parse.urlparse(flow["redirect_to"]).query)["code"][0]
        return self.call("POST /v1/oauth/token", app, probe=False,
                         form={"grant_type": "authorization_code", "code": code, "redirect_uri": REDIRECT})

    # Other services.

    def neighbour(self, path, status, body):
        self.hook.call("PUT", "/answers", {"path": path, "status": status, "body": body}).expect(200)

    def asked(self, path):
        return [s for s in self.hook.call("GET", "/asked").json if s["path"].split("?")[0] == path]

    def wait(self, what, seconds, look):
        """Looks until something is there."""
        end = time.time() + seconds
        while True:
            found = look()
            if found:
                return found
            if time.time() > end:
                raise Failed(f"{what}: not within {seconds} s")
            time.sleep(0.2)

    # All of it.

    def run(self, only=None):
        failed = 0
        for title, run in STORIES:
            if only and only.lower() not in f"{run.__module__} {title}".lower():
                continue
            before = len(self.failures)
            try:
                run(self)
                problem = None
            except Failed as e:
                problem = str(e)
            except Exception:
                problem = traceback.format_exc(limit=-4) if not PUBLIC_LOG else traceback.format_exc(limit=-2)[:1500]
            found = self.failures[before:] + ([problem] if problem else [])
            failed += bool(found)
            self.say(f"  {'FAILED' if found else 'ok'}  {title}")
            for line in found:
                self.say("      " + line)
        left = [c for c in self.api.calls if c not in self.normal]
        before = len(self.failures)
        for call in left:
            self.only_generated(call)
        for line in self.failures[before:]:
            self.say("  FAILED  " + line)
        done = len(self.api.calls) - len(left)
        self.say(f"{done} of {len(self.api.calls)} calls succeeded at least once, with {self.requests} requests to {len(self.copies)} copies")
        for call, why in self.open.items():
            self.say(f"  everybody may ask: {call} ({why})")
        forgotten = [c for c in left if c not in NOT_YET]
        self.say(f"{len(left) - len(forgotten)} calls are open: they got only the generated checks")
        for call in left:
            self.say(f"  open: {call} ({NOT_YET[call]})" if call in NOT_YET else f"  FAILED  no story calls {call}")
        for call in NOT_YET:
            if call not in left:
                self.say(f"  no longer needed in NOT_YET: {call}")
        if self.not_refused:
            print(f"{self.not_refused} requests were not refused that must be", flush=True)
            return False
        if only:
            return not failed
        if done < 100:
            self.say("so few calls prove nothing")
        return not failed and len(self.failures) == before and not forgotten and done >= 100


def main():
    from two_copies import Copy

    parser = argparse.ArgumentParser()
    where = parser.add_mutually_exclusive_group(required=True)
    where.add_argument("--run", help="the name two-copies.sh gave its containers")
    where.add_argument("--ports", help="ports of copies on this computer, separated by commas")
    parser.add_argument("--hook", type=int, help="with --ports: the port of webhook_receiver.py")
    parser.add_argument("--only", help="only stories with this word in their file name or title")
    args = parser.parse_args()
    if args.run:
        copies, hook = [Copy(args.run, 1), Copy(args.run, 2)], Copy(args.run, "hook")
    else:
        copies = [Copy(None, None, int(p)) for p in args.ports.split(",")]
        hook = Copy(None, None, args.hook) if args.hook else None
    for c in copies:
        c.wait_ready()
    for file in sorted((pathlib.Path(__file__).parent / "stories").glob("[!_]*.py")):
        importlib.import_module(file.stem)
    if not Test(copies, hook).run(args.only):
        sys.exit("the API test failed")
    print("API test: everything passed", flush=True)


if __name__ == "__main__":
    main()
