/** lib/server/backend.ts through proxy.ts: which addresses of the site reach the API, and what goes along. Run with `pnpm test`. */
import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { NextRequest } from "next/server";
import { unstable_doesMiddlewareMatch } from "next/experimental/testing/server";
import { config, proxy } from "../proxy";
import { apiPath } from "../lib/api/http";
import { accountsBackendUrl } from "../lib/endpoints";

const SITE = "https://accounts.example.test";
const BACKEND = "https://backend.accounts.example.test";
const KEY = "test-site-key";
const SETTINGS = ["SILICON_ACCOUNTS_BACKEND_URL", "ACCOUNTS_SITE_KEY", "NODE_ENV"];
const before = Object.fromEntries(SETTINGS.map(name => [name, process.env[name]]));

function setting(name: string, value: string | undefined): void {
  if (value === undefined) delete process.env[name];
  else process.env[name] = value;
}

afterEach(() => {
  for (const name of SETTINGS) setting(name, before[name]);
});

const ask = (path: string, init: { method?: string; headers?: Record<string, string>; body?: string } = {}) => proxy(new NextRequest(`${SITE}${path}`, init));
const rewritten = (response: Response) => response.headers.get("x-middleware-rewrite");
/** A request header as it goes on to the API (null: not sent). */
const sent = (response: Response, name: string) => {
  const names = (response.headers.get("x-middleware-override-headers") ?? "").split(",");
  return names.includes(name) ? response.headers.get(`x-middleware-request-${name}`) : null;
};

test("the site forwards /api/v1, the providers' callbacks and /.well-known to the backend, path and query as written", async () => {
  setting("SILICON_ACCOUNTS_BACKEND_URL", `${BACKEND}/`);
  const forwarded = [
    [apiPath("/v1/session"), "/v1/session"],
    [apiPath("/v1/ids/available?id=c%3Aada&x=a%2Bb"), "/v1/ids/available?id=c%3Aada&x=a%2Bb"],
    [apiPath("/v1/accounts/by-id/si%3Atools%2Fdeploy"), "/v1/accounts/by-id/si%3Atools%2Fdeploy"],
    [apiPath("/v1/oauth/callback/google?code=1&state=2"), "/v1/oauth/callback/google?code=1&state=2"],
    ["/.well-known/openid-configuration", "/.well-known/openid-configuration"],
    ["/.well-known/jwks.json", "/.well-known/jwks.json"],
    ["/.well-known/agent.json", "/.well-known/agent.json"],
  ] as const;
  for (const [path, target] of forwarded) {
    assert.equal(unstable_doesMiddlewareMatch({ config, nextConfig: {}, url: path }), true, path);
    assert.equal(rewritten(await ask(path)), `${BACKEND}${target}`, path);
  }
  const apple = await ask("/v1/oauth/callback/apple", { method: "POST", headers: { origin: "https://appleid.apple.com", "content-type": "application/x-www-form-urlencoded" }, body: "code=1&state=2" });
  assert.equal(rewritten(apple), `${BACKEND}/v1/oauth/callback/apple`);
  assert.equal(sent(apple, "origin"), "https://appleid.apple.com");
  const safeApple = await ask("/api/v1/oauth/callback/apple", { method: "POST", headers: { origin: "https://appleid.apple.com", "content-type": "application/x-www-form-urlencoded" }, body: "code=1&state=2" });
  assert.equal(rewritten(safeApple), `${BACKEND}/v1/oauth/callback/apple`);
  assert.equal(sent(safeApple, "origin"), "https://appleid.apple.com");
});

test("the rest of the API is not on the page address: 404, naming the backend", async () => {
  setting("SILICON_ACCOUNTS_BACKEND_URL", BACKEND);
  for (const path of ["/v1", "/v1/me", "/v1/session", "/v1/oauth/token", "/v1/oauth/callback", "/v1/oauth/callback/other", "/v1/oauth/callback/google/x", "/openapi.json"]) {
    assert.equal(unstable_doesMiddlewareMatch({ config, nextConfig: {}, url: path }), true, path);
    const response = await ask(path);
    assert.equal(response.status, 404, path);
    assert.equal(rewritten(response), null, path);
    const { error } = (await response.json()) as { error: { code: string; hint: string } };
    assert.equal(error.code, "not_found", path);
    assert.ok(error.hint.includes(`${BACKEND}${path === "/openapi.json" ? path : "/v1"}`), error.hint);
  }
});

test("a path cannot leave the backend's address", async () => {
  setting("SILICON_ACCOUNTS_BACKEND_URL", BACKEND);
  for (const path of ["/api/v1//evil.example/x", "/api/v1/@evil.example", "/api/v1/..%2f..%2freadyz", "/.well-known//evil.example"]) {
    const target = rewritten(await ask(path));
    assert.ok(target?.startsWith(`${BACKEND}/`), `${path} → ${target}`);
  }
  // Dot segments are resolved before the site looks at the path: /api/v1/../../v1/me is /v1/me, a 404 here.
  assert.equal((await ask("/api/v1/../../v1/me")).status, 404);
  assert.equal((await ask("/.well-known/%2e%2e/v1/me")).status, 404);
});

test("the site names the visitor with its key, and drops both headers when a visitor sends them", async () => {
  setting("SILICON_ACCOUNTS_BACKEND_URL", BACKEND);
  const forged = { "x-accounts-site-key": "forged", "X-Accounts-Visitor-Address": "6.6.6.6", cookie: "__Host-sa_session=abc", origin: SITE, "x-vercel-ip-timezone": "Asia/Kolkata" };

  setting("ACCOUNTS_SITE_KEY", KEY);
  const named = await ask("/api/v1/me", { headers: { ...forged, "x-forwarded-for": "203.0.113.7, 10.0.0.1" } });
  assert.equal(sent(named, "x-accounts-visitor-address"), "203.0.113.7");
  assert.equal(sent(named, "x-accounts-site-key"), KEY);
  for (const name of ["cookie", "origin", "x-vercel-ip-timezone"] as const) assert.equal(sent(named, name), forged[name], name);
  assert.equal(sent(await ask("/api/v1/me", { headers: { "x-real-ip": "2001:db8::7" } }), "x-accounts-visitor-address"), "2001:db8::7");

  // Without an address there is nothing to vouch for, and without a key no proof: neither header goes.
  for (const [key, address] of [[KEY, ""], [KEY, "not-an-address"], [undefined, "203.0.113.7"], [" ", "203.0.113.7"]] as const) {
    setting("ACCOUNTS_SITE_KEY", key);
    const response = await ask("/api/v1/me", { headers: { ...forged, "x-forwarded-for": address } });
    assert.equal(sent(response, "x-accounts-visitor-address"), null, `${key} ${address}`);
    assert.equal(sent(response, "x-accounts-site-key"), null, `${key} ${address}`);
  }
});

test("the site's own calls for a visitor name them the same way", async () => {
  setting("SILICON_ACCOUNTS_BACKEND_URL", BACKEND);
  setting("ACCOUNTS_SITE_KEY", KEY);
  const originalFetch = globalThis.fetch;
  const asked: Array<{ url: string; headers: Headers }> = [];
  globalThis.fetch = async (input, init) => {
    asked.push({ url: String(input), headers: new Headers(init?.headers) });
    return Response.json({});
  };
  try {
    const headers = { "x-forwarded-for": "203.0.113.7", "x-accounts-visitor-address": "6.6.6.6", cookie: "__Host-sa_session=abc" };
    const home = await ask("/", { headers });
    await ask("/embed/v1/buttons?app_id=named-visitor", { headers });
    assert.deepEqual(asked.map(call => call.url), [`${BACKEND}/v1/session`, `${BACKEND}/v1/apps/named-visitor/public`]);
    for (const call of asked) {
      assert.equal(call.headers.get("x-accounts-visitor-address"), "203.0.113.7", call.url);
      assert.equal(call.headers.get("x-accounts-site-key"), KEY, call.url);
    }
    assert.ok(![...home.headers.values()].some(value => value.includes(KEY)), "the key stays out of a page's answer");
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("the backend's address: the setting, else production's in production and this machine's in development; a bad one stops", () => {
  setting("SILICON_ACCOUNTS_BACKEND_URL", undefined);
  setting("NODE_ENV", "production");
  assert.equal(accountsBackendUrl(), "https://backend.accounts.teamofsilicons.com");
  setting("NODE_ENV", "development");
  assert.equal(accountsBackendUrl(), "http://127.0.0.1:8589");
  setting("SILICON_ACCOUNTS_BACKEND_URL", "https://b.company.example/");
  assert.equal(accountsBackendUrl(), "https://b.company.example");
  setting("SILICON_ACCOUNTS_BACKEND_URL", "backend.company.example");
  assert.throws(() => accountsBackendUrl(), /SILICON_ACCOUNTS_BACKEND_URL must be a full http\(s\) address/);
});
