/** The site and the API are two addresses: what proxy.ts answers for the API's paths, and what a page is allowed to call. Run with `pnpm test`. */
import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { NextRequest } from "next/server";
import { unstable_doesMiddlewareMatch } from "next/experimental/testing/server";
import { config, proxy } from "../proxy";
import { GET as discovery } from "../app/.well-known/openid-configuration/route";
import { GET as authorizationServer } from "../app/.well-known/oauth-authorization-server/route";
import { apiUrl, configureApi, sessionReturnUrl } from "../lib/api/http";
import { accountsBackendUrl } from "../lib/endpoints";

const SITE = "https://accounts.example.test";
const BACKEND = "https://backend.accounts.example.test";
const SETTINGS = ["SILICON_ACCOUNTS_BACKEND_URL", "SILICON_ACCOUNTS_URL", "NODE_ENV"];
const before = Object.fromEntries(SETTINGS.map(name => [name, process.env[name]]));

function setting(name: string, value: string | undefined): void {
  if (value === undefined) delete process.env[name];
  else process.env[name] = value;
}

afterEach(() => {
  for (const name of SETTINGS) setting(name, before[name]);
});

const ask = (path: string, init: { method?: string; headers?: Record<string, string>; body?: string } = {}) => proxy(new NextRequest(`${SITE}${path}`, init));
const matches = (path: string) => unstable_doesMiddlewareMatch({ config, nextConfig: {}, url: path });

test("nothing is passed on: provider callbacks and the API's discovery files are redirects, intact", async () => {
  setting("SILICON_ACCOUNTS_BACKEND_URL", `${BACKEND}/`);
  const redirected = [
    ["/oauth/callback/google?code=4%2F0A&state=a%2Bb&scope=x%20y", "/v1/oauth/callback/google?code=4%2F0A&state=a%2Bb&scope=x%20y"],
    ["/oauth/callback/apple?ticket=t%3D1", "/v1/oauth/callback/apple?ticket=t%3D1"],
    ["/.well-known/jwks.json", "/.well-known/jwks.json"],
    ["/.well-known/agent.json", "/.well-known/agent.json"],
    ["/.well-known/spiffe-bundle.json", "/.well-known/spiffe-bundle.json"],
  ] as const;
  for (const [path, target] of redirected) {
    assert.equal(matches(path), true, path);
    const response = await ask(path);
    assert.equal(response.status, 307, path);
    assert.equal(response.headers.get("location"), `${BACKEND}${target}`, path);
    assert.equal(response.headers.get("x-middleware-rewrite"), null, path);
  }
  // Apple posts its answer: only 307 keeps the method and the body.
  const apple = await ask("/oauth/callback/apple", { method: "POST", headers: { origin: "https://appleid.apple.com", "content-type": "application/x-www-form-urlencoded" }, body: "code=1&state=2" });
  assert.deepEqual([apple.status, apple.headers.get("location")], [307, `${BACKEND}/v1/oauth/callback/apple`]);
  // A script on any page may follow a redirected discovery file; a callback is for browsers only.
  assert.equal((await ask("/.well-known/jwks.json")).headers.get("access-control-allow-origin"), "*");
  assert.equal(apple.headers.get("access-control-allow-origin"), null);
});

test("the API is not on the page address: 404, naming the backend", async () => {
  setting("SILICON_ACCOUNTS_BACKEND_URL", BACKEND);
  for (const path of ["/v1", "/v1/me", "/v1/session", "/v1/oauth/token", "/v1/oauth/callback/google", "/api/v1", "/api/v1/me", "/api/v1/session", "/api/v1/oauth/callback/google", "/openapi.json"]) {
    assert.equal(matches(path), true, path);
    const response = await ask(path, { headers: { cookie: "__Host-sa_session=abc" } });
    assert.equal(response.status, 404, path);
    assert.equal(response.headers.get("x-middleware-rewrite"), null, path);
    const { error } = (await response.json()) as { error: { code: string; hint: string } };
    assert.equal(error.code, "not_found", path);
    assert.ok(error.hint.includes(`${BACKEND}${path === "/openapi.json" ? path : "/v1"}`), error.hint);
  }
});

test("a redirect cannot leave the backend's address", async () => {
  setting("SILICON_ACCOUNTS_BACKEND_URL", BACKEND);
  for (const path of ["/.well-known//evil.example", "/.well-known/@evil.example", "/.well-known/..%2f..%2freadyz", "/oauth/callback/google?x=//evil.example"]) {
    const target = (await ask(path)).headers.get("location");
    assert.equal(target && new URL(target).origin, BACKEND, `${path} → ${target}`);
  }
  assert.equal((await ask("/.well-known/%2e%2e/v1/me")).status, 404);
  assert.notEqual((await ask("/oauth/callback/other")).status, 307);
});

test("pages may call the backend, named by the server with each request, and nobody else", async () => {
  for (const backend of [BACKEND, "http://localhost:8589"]) {
    setting("SILICON_ACCOUNTS_BACKEND_URL", backend);
    for (const path of ["/", "/privacy", "/sign-in", "/authorize", "/device"]) {
      const csp = (await ask(path)).headers.get("content-security-policy") ?? "";
      assert.match(csp, new RegExp(`(^|; )connect-src 'self' ${backend.replaceAll(".", "\\.")}(;|$)`), path);
    }
  }
  configureApi({ backendUrl: BACKEND });
  assert.equal(apiUrl("/v1/me"), `${BACKEND}/v1/me`);
  assert.equal(sessionReturnUrl({ to: "/" }), `${BACKEND}/v1/session/return?to=%2F`);
  assert.equal(sessionReturnUrl({ flow: "abc" }), `${BACKEND}/v1/session/return?flow=abc`);
});

test("cookies the backend once set on the page's address are cleared, and only those", async () => {
  setting("SILICON_ACCOUNTS_BACKEND_URL", BACKEND);
  const cookie = "__Host-sa_session=old; __Host-sa_profile_0f3a-1=old; __Host-sa_flow=old; __Host-sa_signup=old; sa_signed_in=1; sa_telemetry=off; other=1; __Host-other=1";
  const response = await ask("/privacy", { headers: { cookie } });
  const cleared = response.headers.getSetCookie();
  assert.deepEqual(cleared.map(line => line.split("=")[0]).sort(), ["__Host-sa_flow", "__Host-sa_profile_0f3a-1", "__Host-sa_session", "__Host-sa_signup"]);
  // A browser takes a __Host- cookie, also one that deletes, only with Secure, Path=/ and no Domain.
  for (const line of cleared) assert.match(line, /^[^=]+=; Path=\/; .*Max-Age=0.*Secure/i, line);
  for (const line of cleared) assert.doesNotMatch(line, /domain/i);
  assert.deepEqual((await ask("/privacy", { headers: { cookie: "sa_signed_in=1" } })).headers.getSetCookie(), []);
  // The old cookie says nothing any more: without the hint "/" is the landing page.
  assert.equal((await ask("/", { headers: { cookie: "__Host-sa_session=old" } })).headers.get("x-middleware-request-x-sa-surface"), "public");

  // Page and backend on one host, two ports: they share cookies, and these are live.
  setting("SILICON_ACCOUNTS_BACKEND_URL", `${SITE}:8443`);
  assert.deepEqual((await ask("/privacy", { headers: { cookie } })).headers.getSetCookie(), []);
});

test("the site answers the discovery document at the issuer itself, for any origin", async () => {
  setting("SILICON_ACCOUNTS_BACKEND_URL", BACKEND);
  setting("SILICON_ACCOUNTS_URL", SITE);
  // crates/oauth/tests/api/discovery.rs compares the same file with the backend's document.
  for (const [name, get] of [["openid-configuration", discovery], ["oauth-authorization-server", authorizationServer]] as const) {
    assert.equal(matches(`/.well-known/${name}`), false, "not redirected");
    const response = get(new Request(`https://preview.example.test/.well-known/${name}`));
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("content-type"), "application/json");
    assert.equal(response.headers.get("access-control-allow-origin"), "*");
    assert.equal(response.headers.get("cache-control"), "public, max-age=300");
    const text = await response.text();
    assert.doesNotMatch(text, /[{]\w+[}]/, "both addresses are filled in");
    const document = JSON.parse(text) as Record<string, string>;
    assert.equal(document.issuer, SITE);
    assert.equal(document.authorization_endpoint, `${SITE}/authorize`);
    for (const key of ["token_endpoint", "userinfo_endpoint", "jwks_uri", "revocation_endpoint", "introspection_endpoint", "device_authorization_endpoint"]) assert.ok(document[key]?.startsWith(`${BACKEND}/`), key);
  }
  // Without settings a production build names production, never the address it happens to be asked at.
  setting("SILICON_ACCOUNTS_URL", undefined);
  setting("SILICON_ACCOUNTS_BACKEND_URL", undefined);
  setting("NODE_ENV", "production");
  const { issuer, token_endpoint } = (await discovery(new Request("https://preview.example.test/")).json()) as Record<string, string>;
  assert.deepEqual([issuer, token_endpoint], ["https://accounts.teamofsilicons.com", "https://backend.accounts.teamofsilicons.com/v1/oauth/token"]);
});

test("the backend's address: the setting, else production's in production and this machine's in development; a bad one stops", () => {
  setting("SILICON_ACCOUNTS_BACKEND_URL", undefined);
  setting("NODE_ENV", "production");
  assert.equal(accountsBackendUrl(), "https://backend.accounts.teamofsilicons.com");
  setting("NODE_ENV", "development");
  assert.equal(accountsBackendUrl(), "http://localhost:8589");
  setting("SILICON_ACCOUNTS_BACKEND_URL", "https://b.company.example/");
  assert.equal(accountsBackendUrl(), "https://b.company.example");
  setting("SILICON_ACCOUNTS_BACKEND_URL", "backend.company.example");
  assert.throws(() => accountsBackendUrl(), /SILICON_ACCOUNTS_BACKEND_URL must be a full http\(s\) address/);
});
