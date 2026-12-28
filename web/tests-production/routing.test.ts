import assert from "node:assert/strict";
import { test } from "node:test";
import { spawn } from "node:child_process";
import { cpSync } from "node:fs";
import { createServer as createHttpServer } from "node:http";
import { createServer } from "node:net";
import { once } from "node:events";
import { join } from "node:path";

/**
 * The deployed entry point (`.next/standalone/server.js`). Run after `pnpm build` with `pnpm test:production-routing`.
 *
 * - Behind Caddy's HTTPS forwarding headers, internal rewrites, like the signed-out `/` to `/landing`, must stay on the
 *   local listener. `next start` doesn't show the bug this guards. Also: /mcp is gone (404: the site runs no MCP server).
 * - The API's addresses on the site: redirected or refused, never passed on, whatever backend the setting names.
 */
const SITE_URL = "https://accounts.teamofsilicons.com";

async function freePort(): Promise<number> {
  const reservation = createServer();
  reservation.listen(0, "127.0.0.1");
  await once(reservation, "listening");
  const port = (reservation.address() as { port: number }).port;
  await new Promise<void>((resolve, reject) => reservation.close(error => (error ? reject(error) : resolve())));
  return port;
}

/** Runs the built site with `settings` until `check` is done with it. */
async function withSite(settings: Record<string, string>, check: (origin: string, diagnostics: () => string) => Promise<void>): Promise<void> {
  const port = await freePort();
  const standalone = join(process.cwd(), ".next/standalone");
  cpSync("public", join(standalone, "public"), { recursive: true });
  cpSync(".next/static", join(standalone, ".next/static"), { recursive: true });
  const server = spawn(process.execPath, [join(standalone, "server.js")], {
    cwd: standalone,
    env: { ...process.env, NODE_ENV: "production", PORT: String(port), HOSTNAME: "127.0.0.1", SILICON_ACCOUNTS_URL: SITE_URL, ...settings },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let diagnostics = "";
  server.stdout.on("data", data => { diagnostics = (diagnostics + data).slice(-4000); });
  server.stderr.on("data", data => { diagnostics = (diagnostics + data).slice(-4000); });
  const origin = `http://127.0.0.1:${port}`;
  try {
    let ready = false;
    for (let attempt = 0; attempt < 200; attempt++) {
      try { if ((await fetch(`${origin}/robots.txt`, { signal: AbortSignal.timeout(1000) })).ok) { ready = true; break; } } catch {}
      await new Promise(resolve => setTimeout(resolve, 50));
    }
    assert.ok(ready, diagnostics);
    await check(origin, () => diagnostics);
  } finally {
    server.kill("SIGTERM");
    await once(server, "exit");
  }
}

test("standalone routing stays internal behind Caddy HTTPS forwarding", { timeout: 60_000 }, () => withSite({ SILICON_ACCOUNTS_BACKEND_URL: "http://127.0.0.1:1" }, async (origin, diagnostics) => {
  for (const forwarded of [false, true]) {
    const headers: Record<string, string> = forwarded
      ? { Host: "accounts.teamofsilicons.com", "X-Forwarded-Host": "accounts.teamofsilicons.com", "X-Forwarded-Proto": "https" }
      : {};
    const home = await fetch(`${origin}/`, { headers, signal: AbortSignal.timeout(10_000) });
    const body = await home.text();
    assert.equal(home.status, 200, `signed-out / forwarded=${forwarded}: ${diagnostics()}`);
    assert.match(body, /<main/, "the landing renders on the server");
    assert.doesNotMatch(body, /modelContext|webmcp/i, "the landing registers no tools in the browser");
    assert.match(home.headers.get("x-middleware-rewrite") ?? "/", /^\//, "internal rewrites stay relative");
    for (const path of ["/llms.txt", "/robots.txt", "/sitemap.xml", "/.well-known/security.txt", "/sign-in"]) {
      const response = await fetch(`${origin}${path}`, { headers, signal: AbortSignal.timeout(10_000) });
      assert.equal(response.status, 200, `${path} forwarded=${forwarded}: ${diagnostics()}`);
      if (path === "/sign-in") assert.doesNotMatch(await response.text(), /modelContext|webmcp/i, "/sign-in registers no tools in the browser");
    }
    const preview = await fetch(`${origin}/__interface`, { headers, signal: AbortSignal.timeout(10_000) });
    assert.equal(preview.status, 200, "the consent preview is public");
    const html = await preview.text();
    assert.match(html, /Accounts, signed in as Anil/);
    assert.match(html, /name="robots" content="noindex, nofollow"/);
    assert.equal(preview.headers.get("set-cookie"), null);
    const otherLab = await fetch(`${origin}/__accounts-signin`, { headers, signal: AbortSignal.timeout(10_000) });
    assert.equal(otherLab.status, 404, "other sign-in experiments stay private");
    // The site runs no MCP server: /mcp is an unknown path, for an MCP client's POST as much as for a browser.
    const initialize = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "test", version: "0" } } });
    for (const method of ["GET", "POST"]) {
      const post = method === "POST";
      const response = await fetch(`${origin}/mcp`, {
        method,
        headers: post ? { ...headers, "Content-Type": "application/json", Accept: "application/json, text/event-stream" } : headers,
        body: post ? initialize : undefined,
        signal: AbortSignal.timeout(10_000),
      });
      const text = await response.text();
      assert.equal(response.status, 404, `${method} /mcp forwarded=${forwarded}: ${diagnostics()}`);
      assert.doesNotMatch(text, /"jsonrpc"/, `${method} /mcp answers no JSON-RPC`);
    }
  }
}));

/** A stand-in for the API that only counts what the site asks it. */
async function standIn(): Promise<{ url: string; asked: string[]; close: () => Promise<void> }> {
  const asked: string[] = [];
  const server = createHttpServer((request, response) => {
    asked.push(`${request.method} ${request.url} ${JSON.stringify(request.headers)}`);
    response.setHeader("content-type", "application/json");
    response.end(JSON.stringify({ allowed_origins: ["https://app.example.test"] }));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return {
    url: `http://127.0.0.1:${(server.address() as { port: number }).port}`,
    asked,
    close: () => new Promise(resolve => { server.close(() => resolve()); server.closeAllConnections(); }),
  };
}

test("the API is at its own address: the site redirects or refuses, and passes nothing on", { timeout: 90_000 }, async () => {
  const backends = [await standIn(), await standIn()];
  try {
    // One build, two backends: the address is read when a request comes in.
    for (const backend of backends) await withSite({ SILICON_ACCOUNTS_BACKEND_URL: backend.url }, async (origin, diagnostics) => {
      const ask = (path: string, init: RequestInit = {}) => fetch(`${origin}${path}`, { redirect: "manual", signal: AbortSignal.timeout(20_000), ...init });
      const cookie = "__Host-sa_session=abc; sa_signed_in=1";

      for (const path of ["/api/v1/session", "/api/v1/me", "/v1/me", "/openapi.json"]) {
        const response = await ask(path, { headers: { cookie } });
        assert.equal(response.status, 404, `${path}: ${diagnostics()}`);
        assert.ok((await response.text()).includes(backend.url), path);
      }
      assert.equal((await ask("/api/v1/me/photo", { method: "POST", headers: { "content-type": "image/png" }, body: Buffer.alloc(1024, "a") })).status, 404);

      const apple = await ask("/oauth/callback/apple", {
        method: "POST",
        headers: { origin: "https://appleid.apple.com", "content-type": "application/x-www-form-urlencoded", "sec-fetch-site": "cross-site" },
        body: "code=one&state=two",
      });
      assert.deepEqual([apple.status, apple.headers.get("location")], [307, `${backend.url}/v1/oauth/callback/apple`], diagnostics());
      const google = await ask("/oauth/callback/google?code=4%2F0A&state=a%2Bb");
      assert.deepEqual([google.status, google.headers.get("location")], [307, `${backend.url}/v1/oauth/callback/google?code=4%2F0A&state=a%2Bb`]);
      const jwks = await ask("/.well-known/jwks.json");
      assert.deepEqual([jwks.status, jwks.headers.get("location")], [307, `${backend.url}/.well-known/jwks.json`]);

      for (const name of ["openid-configuration", "oauth-authorization-server"]) {
        const response = await ask(`/.well-known/${name}`, { headers: { Host: "accounts.teamofsilicons.com" } });
        const document = (await response.json()) as Record<string, string>;
        assert.deepEqual([response.status, document.issuer, document.token_endpoint], [200, SITE_URL, `${backend.url}/v1/oauth/token`], name);
        assert.equal(response.headers.get("access-control-allow-origin"), "*");
      }
      assert.match(await (await ask("/.well-known/security.txt")).text(), /^Contact:/m);
      assert.equal(backend.asked.length, 0, "none of it reached the API through the site");

      // A page render: told the backend's address, never the visitor's cookie to pass on.
      const home = await ask("/", { headers: { cookie } });
      assert.equal(home.status, 200, diagnostics());
      assert.ok((home.headers.get("content-security-policy") ?? "").includes(`connect-src 'self' ${backend.url};`));
      assert.match(home.headers.getSetCookie().join("\n"), /^__Host-sa_session=; Path=\/;/m);
      assert.ok((await home.text()).includes(backend.url), "the page knows where to call");
      const embed = await ask("/embed/v1/buttons?app_id=briefcase", { headers: { cookie } });
      assert.match(embed.headers.get("content-security-policy") ?? "", /frame-ancestors 'self' https:\/\/app\.example\.test/);
      assert.ok(!backend.asked.some(line => line.includes("abc")), backend.asked.join("\n"));
    });
  } finally {
    for (const backend of backends) await backend.close();
  }
});
