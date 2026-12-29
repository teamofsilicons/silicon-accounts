"""The checks of two-copies.sh: two running copies of the image must behave as one service.

Everything here is made up and made for this run. A Carbon signs in through the same calls the
sign-in pages make, and the code comes from the development outbox (GET /v1/dev/outbox), which
exists only outside production.
"""

import argparse
import base64
import http.client
import json
import os
import random
import subprocess
import sys
import threading
import time
import urllib.parse
from concurrent.futures import ThreadPoolExecutor

SITE = os.environ["ACCOUNTS_PUBLIC_URL"]
REDIRECT = "https://notes.example/auth/callback"
APP = "notes-pods"


def docker(*args):
    return subprocess.run(["docker", *args], check=True, capture_output=True, text=True).stdout.strip()


def ok(what):
    print(f"  ok  {what}", flush=True)


def check(condition, what, detail=""):
    if not condition:
        sys.exit(f"  FAILED  {what}  {detail}")
    ok(what)


class Response:
    def __init__(self, status, headers, body):
        self.status, self.headers, self.body = status, headers, body

    @property
    def json(self):
        return json.loads(self.body)

    def expect(self, *statuses):
        if self.status not in statuses:
            raise AssertionError(f"expected {statuses}, got {self.status}: {self.body[:600]!r}")
        return self.json if self.body else None


class Copy:
    """One running copy, reached on its own port."""

    def __init__(self, run, number, port=None):
        self.container = f"{run}-{number}" if run else f"port {port}"
        self.port = port or int(docker("port", self.container, "8080/tcp").splitlines()[0].rsplit(":", 1)[1])

    def connect(self, timeout=30):
        return http.client.HTTPConnection("127.0.0.1", self.port, timeout=timeout)

    def call(self, method, path, body=None, form=None, headers=None, basic=None, bearer=None, visitor=None):
        headers = dict(headers or {})
        if body is not None:
            data = json.dumps(body).encode()
            headers["Content-Type"] = "application/json"
        elif form is not None:
            data = urllib.parse.urlencode(form).encode()
            headers["Content-Type"] = "application/x-www-form-urlencoded"
        else:
            data = None
        if basic:
            headers["Authorization"] = "Basic " + base64.b64encode(":".join(basic).encode()).decode()
        if bearer:
            headers["Authorization"] = f"Bearer {bearer}"
        headers["X-Forwarded-For"] = visitor or "203.0.113.1"
        c = self.connect()
        try:
            c.request(method, path, data, headers)
            r = c.getresponse()
            return Response(r.status, r.headers, r.read())
        finally:
            c.close()

    def wait_ready(self, seconds=60):
        end = time.time() + seconds
        while time.time() < end:
            try:
                if self.call("GET", "/readyz").status == 200:
                    return
            except OSError:
                pass
            time.sleep(0.25)
        sys.exit(f"{self.container} was not ready within {seconds} s")


class Browser:
    """Plays a browser at the account site: keeps cookies, sends the site's Origin, and spreads its
    requests over the copies in turn, as a load balancer does."""

    def __init__(self, copies):
        self.copies, self.turn, self.cookies = copies, 0, {}
        self.visitor = f"198.51.{random.randrange(256)}.{random.randrange(256)}"

    def call(self, method, path, body=None):
        copy = self.copies[self.turn % len(self.copies)]
        self.turn += 1
        headers = {"Origin": SITE}
        if self.cookies:
            headers["Cookie"] = "; ".join(f"{k}={v}" for k, v in self.cookies.items())
        r = copy.call(method, path, body, headers=headers, visitor=self.visitor)
        for line in r.headers.get_all("Set-Cookie") or []:
            name, value = line.split(";", 1)[0].split("=", 1)
            if value:
                self.cookies[name] = value
            else:
                self.cookies.pop(name, None)
        return r

    def sign_in(self, email, app=APP):
        """The hosted sign-in from start to finish; returns the code the app gets."""
        flow = self.call(
            "POST", "/v1/flows", {"app_id": app, "redirect_uri": REDIRECT, "state": "s1"}
        ).expect(200, 201)["flow"]
        step = lambda path, body: self.call("POST", f"/v1/flows/{flow['id']}/{path}", body).expect(200, 201)["flow"]
        flow = step("email", {"email": email})
        flow = step("verify", {"code": outbox_code(self.copies[0], email)})
        for _ in range(8):
            if flow["step"] == "complete":
                query = urllib.parse.parse_qs(urllib.parse.urlparse(flow["redirect_to"]).query)
                return query["code"][0]
            if flow["step"] == "signup":
                name = email.split("@")[0]
                flow = step(
                    "signup",
                    {"display_name": name, "id": f"c:{name}", "timezone": "Asia/Kolkata", "dob": "1990-01-02"},
                )
            elif flow["step"] == "details":
                flow = step("details/continue", {"share": []})
            elif flow["step"] == "review":
                flow = step("review", {"approve": True})
            else:
                raise AssertionError(f"unexpected step: {flow}")
        raise AssertionError("the sign-in did not finish")


def outbox_code(copy, email):
    """The newest code sent to an address, from the development outbox."""
    path = "/v1/dev/outbox?limit=1&to=" + urllib.parse.quote(email)
    return copy.call("GET", path).expect(200)["items"][0]["code"]


class Stream(threading.Thread):
    """An app's open event stream on one copy."""

    def __init__(self, copy, basic):
        super().__init__(daemon=True)
        self.copy, self.basic = copy, basic
        self.events, self.closed = [], threading.Event()
        headers = {
            "Authorization": "Basic " + base64.b64encode(":".join(basic).encode()).decode(),
            "Accept": "text/event-stream",
        }
        self.connection = copy.connect(timeout=120)
        self.connection.request("GET", "/v1/events/stream?receiver=main", headers=headers)
        self.response = self.connection.getresponse()
        if self.response.status != 200:
            raise AssertionError(f"stream: {self.response.status} {self.response.read()[:400]!r}")
        self.start()

    def run(self):
        event = {}
        try:
            for raw in self.response:
                line = raw.decode().rstrip("\r\n")
                if not line:
                    if event.get("data"):
                        self.events.append((time.time(), event))
                    event = {}
                elif not line.startswith(":"):
                    key, _, value = line.partition(":")
                    event[key] = event.get(key, "") + value.removeprefix(" ")
        except (OSError, http.client.HTTPException, ValueError, AttributeError):
            pass
        self.closed.set()

    def happened(self, kind="account."):
        """The events so far whose type starts like this."""
        return [e for _, e in self.events if e.get("event", "").startswith(kind)]

    def acknowledge(self, event, copy=None):
        """Any copy may take it, also another one than the stream was on."""
        (copy or self.copy).call("POST", "/v1/events/ack", {"receiver": "main", "id": int(event["id"])}, basic=self.basic).expect(204)

    def wait_for(self, kind, seconds=10):
        end = time.time() + seconds
        while time.time() < end:
            for at, e in self.events:
                if e.get("event") == kind:
                    return at, e
            time.sleep(0.02)
        sys.exit(f"  FAILED  no '{kind}' on the stream within {seconds} s; got {[e for _, e in self.events]}")


def register_app(copy, secret, webhook=None):
    """What Silicon Apps does: registers the app with its secret. The owner is created with it."""
    app = {
        "app_id": APP,
        "name": "Notes",
        "owner_id": "c:notes-owner",
        "owner_email": "notes-owner@example.test",
        "secret": secret,
        "signin_defaults": {"redirect_uris": [REDIRECT], "required_fields": ["email"]},
    }
    if webhook:
        app["webhook_url"] = webhook
        app["webhook_secret"] = "whsec_" + os.urandom(24).hex()
    return copy.call(
        "POST", "/v1/internal/apps/sync", {"apps": [app]}, bearer=os.environ["TOS_APPS_TOKEN"]
    ).expect(200)


def new_secret():
    return "sa_app_" + os.urandom(24).hex()


def tokens(copy, secret, **form):
    return copy.call("POST", "/v1/oauth/token", form=form, basic=(APP, secret))


def sql(run, query):
    return docker("exec", os.environ["TOS_DB"], "psql", "-U", "postgres", "-d", "accounts", "-Atc", query)


class Connections(threading.Thread):
    """Watches how many database connections the copies hold together."""

    def __init__(self, run):
        super().__init__(daemon=True)
        self.of_run, self.most, self.on = run, 0, True
        self.start()

    def run(self):
        while self.on:
            query = "select count(*) from pg_stat_activity where datname='accounts' and pid<>pg_backend_pid()"
            self.most = max(self.most, int(sql(self.of_run, query)))
            time.sleep(0.2)


def start(run):
    print("0. both copies start and answer", flush=True)
    copies = [Copy(run, 1), Copy(run, 2)]
    for c in copies:
        c.wait_ready()
        ok(f"{c.container}: /readyz")
        check(c.call("GET", "/healthz").body == b"ok", f"{c.container}: /healthz")
        found = c.call("GET", "/.well-known/openid-configuration").expect(200)
        check(found["issuer"] == SITE, f"{c.container}: discovery names the issuer", found["issuer"])
    keys = [c.call("GET", "/.well-known/jwks.json").expect(200) for c in copies]
    check(keys[0] == keys[1], "both copies sign with the same keys")
    return copies


def part1(run, state):
    one, two = copies = start(run)
    idle = docker("stats", "--no-stream", "--format", "{{.Name}} {{.MemUsage}}", one.container, two.container)
    print("  memory when idle:", idle.replace("\n", "; "), flush=True)
    watch = Connections(run)

    print("1. what one copy saves, the other can use", flush=True)
    secret = new_secret()
    hook = f"http://{run}-hook:8080/"
    register_app(one, secret, hook)
    ada = Browser(copies)
    code = ada.sign_in("ada@example.test")
    ok("a sign-in whose every step lands on the other copy")
    me = [c.call("GET", "/v1/me", headers={"Cookie": f"sa_session={ada.cookies['sa_session']}"}).expect(200) for c in copies]
    check(me[0]["id"] == "c:ada" and me[0] == me[1], "the browser's session works on both copies")
    first = tokens(two, secret, grant_type="authorization_code", code=code, redirect_uri=REDIRECT).expect(200)
    ok("a code given out by one copy is exchanged on the other")
    for c in copies:
        info = c.call("GET", "/v1/userinfo", bearer=first["access_token"]).expect(200)
        check(info["sub"] == first["account"]["uuid"], f"{c.container}: the access token works")
    second = tokens(one, secret, grant_type="refresh_token", refresh_token=first["refresh_token"]).expect(200)
    third = tokens(two, secret, grant_type="refresh_token", refresh_token=second["refresh_token"]).expect(200)
    ok("a refresh token from one copy works on the other, and the next one back")

    # The same refresh sent to both at the same moment with one operation key, as a client that got
    # no answer does: one sign-in, one new token.
    def same_refresh(c):
        form = {"grant_type": "refresh_token", "refresh_token": third["refresh_token"]}
        for _ in range(20):
            r = c.call("POST", "/v1/oauth/token", form=form, basic=(APP, secret), headers={"Idempotency-Key": "one-refresh"})
            if r.status != 409:
                return r.expect(200)
            time.sleep(0.2)
        raise AssertionError("still in progress")

    with ThreadPoolExecutor(2) as pool:
        both = list(pool.map(same_refresh, copies))
    check(both[0]["refresh_token"] == both[1]["refresh_token"], "one refresh sent to both copies gives one new token")

    silicon = ada.call("POST", "/v1/me/silicons", {"id": "si:ada-helper", "display_name": "Ada's helper"}).expect(201)
    login = two.call("POST", "/v1/silicons/login", {"id": "si:ada-helper", "stk": silicon["stk"]}).expect(200)
    slt = one.call("POST", "/v1/me/short-lived-tokens", {"app_id": APP}, bearer=login["access_token"]).expect(200, 201)
    helper = tokens(two, secret, grant_type="slt", slt=slt["slt"]).expect(200)
    check(helper["account"]["id"] == "si:ada-helper", "a Silicon made on one copy signs in to the app through both")

    old, secret = secret, new_secret()
    register_app(one, secret, None)
    refused = tokens(two, old, grant_type="refresh_token", refresh_token=both[0]["refresh_token"])
    check(refused.status == 401, "a replaced app secret stops at once on the other copy", refused.status)

    print("2. an event stream on one copy hears what the other does", flush=True)
    two.call(
        "POST", f"/v1/apps/{APP}/subscriptions", {"delivery": "stream", "updates": None}, basic=(APP, secret)
    ).expect(201)
    stream = Stream(one, (APP, secret))
    time.sleep(1)
    started = time.time()
    two.call("PATCH", "/v1/me", {"display_name": "Ada L."}, headers={"Cookie": f"sa_session={ada.cookies['sa_session']}", "Origin": SITE}).expect(200)
    at, event = stream.wait_for("account.updated")
    stream.acknowledge(event)
    ok(f"the event arrived after {at - started:.1f} s")

    print("3. work on a timer happens once", flush=True)
    rows = [{"email": f"import{i}@example.test", "display_name": f"Import {i}"} for i in range(1200)]
    job = one.call("POST", f"/v1/apps/{APP}/imports", {"rows": rows, "options": {}}, basic=(APP, secret)).expect(200, 201, 202)["job"]
    for i in range(30):
        two.call("POST", f"/v1/apps/{APP}/webhook/test", basic=(APP, secret)).expect(200, 201, 202)
    end = time.time() + 90
    while True:
        done = two.call("GET", f"/v1/apps/{APP}/imports/{job['id']}", basic=(APP, secret)).expect(200)
        done = done.get("job", done)
        if done["status"] in ("completed", "failed") or time.time() > end:
            break
        time.sleep(0.5)
    check(done["status"] == "completed" and done["counts"]["created"] == 1200, "an import made 1200 accounts, once each", done)
    waiting = "select count(*) from webhook_deliveries where status='pending'"
    while int(sql(run, waiting)) and time.time() < end:
        time.sleep(0.5)
    receiver = Copy(run, "hook")
    seen = receiver.call("GET", "/").json
    pings = [s for s in seen if s["type"] == "ping"]
    check(len(pings) == 30 and len({s["event"] for s in seen}) == len(seen), "every webhook was sent exactly once", f"{len(pings)} pings, {len(seen)} in all")

    print("many sign-ins at once, with 5 database connections per copy", flush=True)

    def one_sign_in(i):
        b = Browser(copies if i % 2 else copies[::-1])
        code = b.sign_in(f"crowd{i}@example.test")
        return tokens(copies[i % 2], secret, grant_type="authorization_code", code=code, redirect_uri=REDIRECT).expect(200)

    started = time.time()
    with ThreadPoolExecutor(40) as pool:
        crowd = list(pool.map(one_sign_in, range(120)))
    check(len(crowd) == 120, f"120 new Carbons signed in, 40 at a time, in {time.time() - started:.1f} s")

    print("4. copy 1 is told to stop in the middle of requests", flush=True)
    ready, failures, answered, going = {one, two}, [], [0], [True]

    def health():  # a load balancer: looks every second, and sends requests only to ready copies
        while going[0]:
            for c in copies:
                try:
                    good = c.call("GET", "/readyz").status == 200
                except OSError:
                    good = False
                (ready.add if good else ready.discard)(c)
            time.sleep(1)

    def visitor(i):
        mine = crowd[i]
        while going[0]:
            c = random.choice(list(ready) or copies)
            try:
                if i % 3:
                    r = c.call("GET", "/v1/userinfo", bearer=mine["access_token"])
                else:
                    r = tokens(c, secret, grant_type="refresh_token", refresh_token=mine["refresh_token"])
                    mine = r.json if r.status == 200 else mine
                if r.status != 200:
                    failures.append((c.container, r.status, r.body[:200]))
            except (OSError, http.client.HTTPException) as e:
                failures.append((c.container, repr(e)))
            answered[0] += 1

    # An upload that copy 1 is still receiving when it is told to stop.
    def slow_upload():
        body = json.dumps({"rows": [{"email": "slow@example.test"}], "options": {}}).encode()
        c = one.connect(timeout=40)
        c.putrequest("POST", f"/v1/apps/{APP}/imports")
        c.putheader("Content-Type", "application/json")
        c.putheader("Content-Length", str(len(body)))
        c.putheader("Authorization", "Basic " + base64.b64encode(f"{APP}:{secret}".encode()).decode())
        c.endheaders()
        for i in range(8):
            c.send(body[i * len(body) // 8 : (i + 1) * len(body) // 8])
            time.sleep(1)
        r = c.getresponse()
        return r.status, r.read()

    with ThreadPoolExecutor(26) as pool:
        balancer = pool.submit(health)
        visitors = [pool.submit(visitor, i) for i in range(24)]
        time.sleep(2)
        upload = pool.submit(slow_upload)
        time.sleep(1)
        stopper = subprocess.Popen(["docker", "stop", "-t", "30", one.container], stdout=subprocess.DEVNULL)
        told = time.time()
        time.sleep(0.7)
        r = one.call("GET", "/readyz")
        check(r.status == 503, "/readyz says 503 at once", r.status)
        at, closed = stream.wait_for("stream.closed")
        check("server_restarting" in closed["data"], f"the stream was told to reconnect after {at - told:.1f} s")
        stopper.wait()
        took = time.time() - told
        time.sleep(2)
        going[0] = False
        for v in visitors + [balancer]:
            v.result()
        status, body = upload.result()
    check(status in (200, 201, 202), "the upload copy 1 was receiving was finished", (status, body[:300]))
    check(not failures, f"none of {answered[0]} requests failed", failures[:5])
    code = docker("inspect", "-f", "{{.State.ExitCode}}", one.container)
    check(code == "0" and took < 28, f"copy 1 stopped by itself in {took:.1f} s, exit code {code}")
    stream.acknowledge(stream.happened()[-1], two)
    two.call("PATCH", "/v1/me", {"display_name": "Ada again"}, headers={"Cookie": f"sa_session={ada.cookies['sa_session']}", "Origin": SITE}).expect(200)
    _, event = Stream(two, (APP, secret)).wait_for("account.updated")
    check("Ada again" in event["data"], "nothing that was acknowledged comes again", event)
    ok("the stream goes on at copy 2 from the last acknowledged event")

    watch.on = False
    check(watch.most <= 12, f"at most {watch.most} database connections, 5 per copy and one that listens")
    state.update(
        secret=secret,
        session=ada.cookies["sa_session"],
        refresh=both[0]["refresh_token"],
        accounts=sql(run, "select count(*) from accounts"),
    )


def part2(run, state):
    print("5. nothing was lost", flush=True)
    copies = [Copy(run, 1), Copy(run, 2)]
    for c in copies:
        c.wait_ready()
        me = c.call("GET", "/v1/me", headers={"Cookie": f"sa_session={state['session']}"}).expect(200)
        check(me["display_name"] == "Ada again", f"{c.container}: the browser is still signed in")
    refresh = state["refresh"]
    for c in copies:
        refresh = tokens(c, state["secret"], grant_type="refresh_token", refresh_token=refresh).expect(200)["refresh_token"]
    ok("the app's refresh token still works, on both")
    check(sql(run, "select count(*) from accounts") == state["accounts"], f"all {state['accounts']} accounts are there")


class Alone:
    """The only copy, reached through a load balancer: while it isn't ready, requests wait."""

    def __init__(self, run):
        self.of_run, self.copy, self.failures = run, None, []
        self.ready, self.on = threading.Event(), True
        threading.Thread(target=self.look, daemon=True).start()

    def look(self):
        while self.on:
            try:
                copy = Copy(self.of_run, 1)
                good = copy.call("GET", "/readyz").status == 200
            except (OSError, http.client.HTTPException, subprocess.CalledProcessError, IndexError):
                good = False
            if good:
                self.copy = copy
                self.ready.set()
            else:
                self.ready.clear()
            time.sleep(0.3)

    def call(self, method, path, *args, **more):
        if not self.ready.wait(90):
            raise AssertionError("the only copy didn't come back within 90 s")
        try:
            return self.copy.call(method, path, *args, **more)
        except (OSError, http.client.HTTPException) as e:
            self.failures.append(f"{method} {path.split('?')[0]}: {e!r}")
            raise


def alone(run, state):
    """One copy only, stopped while it works, and started again with nothing kept: its disk is
    read-only and /tmp is gone. Then the same with a crash in the middle of an import."""
    print("one copy alone stops in the middle of work and starts again", flush=True)
    one = Alone(run)
    secret, container = state["secret"], f"{run}-1"
    receiver = Copy(run, "hook")
    receiver.call("PUT", "/slow", {"seconds": 2}).expect(200)
    before = len(receiver.call("GET", "/").json)

    def new_import(name, count):
        rows = [{"email": f"{name}{i}@example.test", "display_name": f"{name} {i}"} for i in range(count)]
        body = {"rows": rows, "options": {}}
        return one.call("POST", f"/v1/apps/{APP}/imports", body, basic=(APP, secret)).expect(202)["job"]["id"]

    def look_at(job):
        return one.call("GET", f"/v1/apps/{APP}/imports/{job}", basic=(APP, secret)).expect(200)["job"]

    def until(what, seconds, look):
        end = time.time() + seconds
        while not look():
            if time.time() > end:
                sys.exit(f"  FAILED  {what}: not within {seconds} s")
            time.sleep(0.1)

    def people(name):
        return int(sql(run, f"select count(*) from account_emails where email like '{name}%@example.test'"))

    going = [True]

    def sign_ins(i):
        done = 0
        while going[0]:
            b = Browser([one])
            code = b.sign_in(f"alone{i}x{done}@example.test")
            tokens(one, secret, grant_type="authorization_code", code=code, redirect_uri=REDIRECT).expect(200)
            done += 1
        return done

    for how in ("stop", "kill"):
        with ThreadPoolExecutor(20) as pool:
            going[0] = True
            visitors = [pool.submit(sign_ins, i) for i in range(12)] if how == "stop" else []
            rows = 20000
            job = new_import(how, rows)
            if how == "stop":
                pings = [one.call("POST", f"/v1/apps/{APP}/webhook/test", basic=(APP, secret)).expect(202)["event_id"] for _ in range(150)]
            until("the import has begun", 60, lambda: people(how) > 0)
            started = time.time()
            docker("stop", "-t", "30", container) if how == "stop" else docker("kill", container)
            made = people(how)
            check(0 < made < rows, f"{how}: the import was in the middle, {made} of {rows} rows")
            if how == "stop":
                code = docker("inspect", "-f", "{{.State.ExitCode}}", container)
                check(code == "0", f"it stopped by itself in {time.time() - started:.1f} s", code)
                waiting = int(sql(run, "select count(*) from webhook_deliveries where status='pending'"))
                check(waiting > 0, f"{waiting} webhooks were waiting")
            docker("start", container)
            one.ready.clear()
            until("the copy is ready again", 60, one.ready.is_set)
            ok(f"ready again {time.time() - started:.1f} s after the {how}")
            time.sleep(3)
            going[0] = False
            signed_in = sum(v.result() for v in visitors)
        if how == "stop":
            check(not one.failures and signed_in >= 12, f"no request failed, {signed_in} Carbons signed in meanwhile", one.failures[:3])
            check(people("alone") == signed_in, "each of them has one account")
            receiver.call("PUT", "/slow", {"seconds": 0}).expect(200)
            until("all webhooks are sent", 120, lambda: not int(sql(run, "select count(*) from webhook_deliveries where status='pending'")))
            events = [s["event"] for s in receiver.call("GET", "/").json[before:]]
            check(set(pings) <= set(events) and len(set(events)) == len(events), f"{len(events)} webhooks arrived, each once")
        until("the import is finished", 180, lambda: look_at(job)["status"] in ("completed", "failed"))
        done = look_at(job)
        check(done["status"] == "completed" and done["counts"]["created"] == rows and people(how) == rows,
              f"{how}: the import went on and made {rows} accounts, once each", (done["status"], done["counts"], people(how)))
    one.on = False
    state["accounts"] = sql(run, "select count(*) from accounts")


def rename(copy, state, name):
    """One event for the app's stream: the Carbon changes its display name."""
    headers = {"Cookie": f"sa_session={state['session']}", "Origin": SITE}
    copy.call("PATCH", "/v1/me", {"display_name": name}, headers=headers).expect(200)


def before_move(run, state):
    copies = [Copy(run, 1), Copy(run, 2)]
    for c in copies:
        c.wait_ready()
    state["secret"] = new_secret()
    register_app(copies[0], state["secret"])
    bea = Browser(copies)
    code = bea.sign_in("bea@example.test")
    signed_in = tokens(copies[0], state["secret"], grant_type="authorization_code", code=code, redirect_uri=REDIRECT)
    state["refresh"] = signed_in.expect(200)["refresh_token"]
    state["session"] = bea.cookies["sa_session"]
    copies[0].call("POST", f"/v1/apps/{APP}/subscriptions", {"delivery": "stream"}, basic=(APP, state["secret"])).expect(201)
    # Postgres numbers its transactions. This one has counted much further than a new one.
    subprocess.run(
        ["docker", "exec", "-e", "PGOPTIONS=-csynchronous_commit=off", os.environ["TOS_DB"], "psql", "-q", "-U", "postgres",
         "-d", "accounts", "-c",
         "do $$ begin for i in 1..100000 loop perform pg_current_xact_id(); commit; end loop; end $$"],
        check=True,
    )
    stream = Stream(copies[0], (APP, state["secret"]))
    time.sleep(1)
    rename(copies[1], state, "Seen")
    _, seen = stream.wait_for("account.updated")
    stream.acknowledge(seen)
    stream.connection.close()
    for i in range(3):
        rename(copies[i % 2], state, f"Missed {i}")
    state.update(accounts=sql(run, "select count(*) from accounts"))


def after_move(run, state):
    copies = [Copy(run, 1), Copy(run, 2)]
    for c in copies:
        c.wait_ready()
        c.call("GET", "/v1/me", headers={"Cookie": f"sa_session={state['session']}"}).expect(200)
    ok("the browser is still signed in on both copies")
    refresh = state["refresh"]
    for c in copies:
        refresh = tokens(c, state["secret"], grant_type="refresh_token", refresh_token=refresh).expect(200)["refresh_token"]
    ok("the app's refresh token from before the move still works, on both")
    check(sql(run, "select count(*) from accounts") == state["accounts"], f"all {state['accounts']} accounts are there")
    for c in copies:
        stream = Stream(c, (APP, state["secret"]))
        end = time.time() + 10
        while len(stream.happened()) < 3 and time.time() < end:
            time.sleep(0.02)
        started = time.time()
        rename(copies[0], state, "After the move" if c is copies[0] else "Later")
        while len(stream.happened()) < (4 if c is copies[0] else 5) and time.time() < end:
            time.sleep(0.02)
        got = [json.loads(e["data"])["data"]["account"]["display_name"] for e in stream.happened()]
        want = ["Missed 0", "Missed 1", "Missed 2", "After the move"] + (["Later"] if c is copies[1] else [])
        check(got == want, f"{c.container}: the app gets what it missed, in order, and what is new", got)
        took = stream.events[-1][0] - started
        check(took < 2, f"{c.container}: the new event arrived after {took:.1f} s")
    docker("restart", copies[0].container)
    Copy(run, 1).wait_ready()
    encrypted = "select bool_and(s.ssl) from pg_stat_activity a join pg_stat_ssl s using (pid) where a.client_addr is not null"
    check(sql(run, encrypted) == "t", "every connection to the database is encrypted")


def production(run, state):
    """The image as the real servers start it: copy 1 with only what deploy/pod.yaml needs, copy 2 with
    every name in it."""
    site, api = os.environ["ACCOUNTS_PUBLIC_URL"], os.environ["SILICON_ACCOUNTS_BACKEND_URL"]
    for number, how in ((1, "with only the names it needs"), (2, "with every name")):
        c = Copy(run, number)
        c.wait_ready()
        ok(f"{how}, it starts and answers /readyz")
        found = c.call("GET", "/.well-known/openid-configuration").expect(200)
        check(found["issuer"] == site, "the issuer is the account site", found["issuer"])
        ours = {k: found[k] for k in ("token_endpoint", "userinfo_endpoint", "jwks_uri")}
        check(all(v.startswith(f"{api}/") for v in ours.values()), "the API has its own address", ours)
        keys = c.call("GET", "/.well-known/jwks.json").expect(200)["keys"]
        ids = {k["kid"] for k in keys}
        check(os.environ["ACCOUNTS_JWT_KEY_ID"] in ids, "its signing key is published", keys)
        check(("made-up-next" in ids) == (number == 2), "the next signing key is published only where it's set", keys)
        check(c.call("GET", "/v1/dev/outbox").status == 404, "nobody can read codes from the development outbox")
    encrypted = (
        "select bool_and(s.ssl) from pg_stat_activity a join pg_stat_ssl s using (pid) "
        "where a.client_addr is not null and a.datname = 'production'"
    )
    check(sql(run, encrypted) == "t", "every connection to the database is encrypted")


if __name__ == "__main__":
    parts = {"part1": part1, "part2": part2, "alone": alone, "before-move": before_move, "after-move": after_move, "production": production}
    parser = argparse.ArgumentParser()
    parser.add_argument("--run", required=True)
    parser.add_argument("part", choices=["start", *parts])
    args = parser.parse_args()
    if args.part == "start":
        start(args.run)
        sys.exit(0)
    # What the next part needs to know stays in a container, never on this computer's disk.
    keep, holder = "/tmp/two-copies-state", f"{args.run}-hook"
    kept = {} if args.part == "part1" else json.loads(docker("exec", holder, "cat", keep))
    parts[args.part](args.run, kept)
    subprocess.run(
        ["docker", "exec", "-i", holder, "sh", "-c", f"umask 077; cat > {keep}"],
        input=json.dumps(kept), text=True, check=True,
    )
