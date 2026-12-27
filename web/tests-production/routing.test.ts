import assert from "node:assert/strict";
import { test } from "node:test";
import { spawn } from "node:child_process";
import { cpSync } from "node:fs";
import { createServer as createHttpServer, type IncomingMessage } from "node:http";
import { createServer } from "node:net";
import { once } from "node:events";
import { join } from "node:path";

/**
 * The deployed entry point (`.next/standalone/server.js`). Run after `pnpm build` with `pnpm test:production-routing`.
 *
 * - Behind Caddy's HTTPS forwarding headers, internal rewrites, like the signed-out `/` to `/landing`, must stay on the
 *   local listener. `next start` doesn't show the bug this guards. Also: /mcp is gone (404: the site runs no MCP server).
 * - The API behind the site, against a stand-in backend: what is forwarded, what goes along, and what never comes back.
 */
const SITE_URL = "https://accounts.teamofsilicons.com";
const SITE_KEY = `test-only-${"k".repeat(24)}`;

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

interface Received { method: string; url: string; headers: IncomingMessage["headers"]; bytes: number; body: string }

/** A stand-in for the API: keeps what it received and answers a few paths the way the API does. */
async function standIn(name: string): Promise<{ url: string; received: Received[]; close: () => Promise<void> }> {
  const received: Received[] = [];
  const server = createHttpServer((request, response) => {
    const chunks: Buffer[] = [];
    request.on("data", (chunk: Buffer) => chunks.push(chunk));
    request.on("end", () => {
      const body = Buffer.concat(chunks);
      const url = request.url ?? "";
      received.push({ method: request.method ?? "", url, headers: request.headers, bytes: body.length, body: body.subarray(0, 200).toString() });
      const path = url.split("?")[0]!;
      if (path === "/v1/events/stream") {
        response.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" });
        response.write("data: first\n\n");
        setTimeout(() => response.end("data: last\n\n"), 1500);
        return;
      }
      if (path.startsWith("/v1/oauth/callback/")) {
        response.writeHead(303, { location: `${SITE_URL}/authorize/flow/flow_1`, "set-cookie": "__Host-sa_session=signed-in; Path=/; HttpOnly; Secure; SameSite=Lax" });
        response.end();
        return;
      }
      response.setHeader("content-type", "application/json");
      response.setHeader("x-stand-in", name);
      if (path === "/v1/session") response.setHeader("set-cookie", ["__Host-sa_session=renewed; Path=/; HttpOnly; Secure; SameSite=Lax", "second=2; Path=/"]);
      response.end(JSON.stringify({ from: name, path: url }));
    });
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return {
    url: `http://127.0.0.1:${(server.address() as { port: number }).port}`,
    received,
    close: () => new Promise(resolve => { server.close(() => resolve()); server.closeAllConnections(); }),
  };
}

test("the API behind the site: forwarded paths, the visitor's address, and the key that stays on the server", { timeout: 90_000 }, async () => {
  const first = await standIn("first");
  const second = await standIn("second");
  try {
    await withSite({ SILICON_ACCOUNTS_BACKEND_URL: first.url, ACCOUNTS_SITE_KEY: SITE_KEY }, async (origin, diagnostics) => {
      const ask = async (path: string, init: RequestInit = {}) => {
        const response = await fetch(`${origin}${path}`, { redirect: "manual", signal: AbortSignal.timeout(20_000), ...init });
        const text = await response.text();
        const everything = [...response.headers].map(([name, value]) => `${name}: ${value}`).join("\n") + text;
        assert.ok(!everything.includes(SITE_KEY), `${path}: the key reached the browser`);
        assert.doesNotMatch(everything, /x-accounts-site-key|x-accounts-visitor-address|x-middleware-request/i, path);
        return { status: response.status, headers: response.headers, text };
      };

      const session = await ask("/api/v1/session?x=a%2Bb&y=c%3Aada", {
        headers: {
          cookie: "__Host-sa_session=abc", origin: SITE_URL, "x-forwarded-for": "203.0.113.7, 10.0.0.1", "x-vercel-ip-timezone": "Asia/Kolkata",
          "x-accounts-site-key": "forged", "x-accounts-visitor-address": "6.6.6.6",
        },
      });
      const call = first.received.at(-1)!;
      assert.equal(session.status, 200, diagnostics());
      assert.equal(call.url, "/v1/session?x=a%2Bb&y=c%3Aada");
      assert.equal(call.headers.cookie, "__Host-sa_session=abc");
      assert.equal(call.headers.origin, SITE_URL);
      assert.equal(call.headers["x-vercel-ip-timezone"], "Asia/Kolkata");
      assert.equal(call.headers["x-accounts-visitor-address"], "203.0.113.7");
      assert.equal(call.headers["x-accounts-site-key"], SITE_KEY);
      assert.deepEqual(session.headers.getSetCookie(), ["__Host-sa_session=renewed; Path=/; HttpOnly; Secure; SameSite=Lax", "second=2; Path=/"]);
      assert.equal(session.headers.get("x-stand-in"), "first");

      const before = first.received.length;
      for (const path of ["/v1/me", "/v1/session", "/v1/oauth/token", "/openapi.json", "/api/v1/../../v1/me"]) assert.equal((await ask(path)).status, 404, path);
      assert.equal(first.received.length, before, "a refused address never reaches the API");

      const apple = await ask("/v1/oauth/callback/apple", {
        method: "POST",
        headers: { origin: "https://appleid.apple.com", "content-type": "application/x-www-form-urlencoded", "sec-fetch-site": "cross-site" },
        body: "code=one&state=two",
      });
      assert.equal(apple.status, 303, diagnostics());
      assert.equal(apple.headers.get("location"), `${SITE_URL}/authorize/flow/flow_1`);
      assert.match(apple.headers.get("set-cookie") ?? "", /^__Host-sa_session=signed-in;/);
      assert.deepEqual([first.received.at(-1)!.url, first.received.at(-1)!.body, first.received.at(-1)!.headers.origin], ["/v1/oauth/callback/apple", "code=one&state=two", "https://appleid.apple.com"]);
      assert.equal((await ask("/v1/oauth/callback/google?code=1&state=2")).status, 303);
      const safeApple = await ask("/api/v1/oauth/callback/apple", {
        method: "POST",
        headers: { origin: "https://appleid.apple.com", "content-type": "application/x-www-form-urlencoded", "sec-fetch-site": "cross-site" },
        body: "code=one&state=two",
      });
      assert.equal(safeApple.status, 303, diagnostics());
      assert.deepEqual([first.received.at(-1)!.url, first.received.at(-1)!.body, first.received.at(-1)!.headers.origin], ["/v1/oauth/callback/apple", "code=one&state=two", "https://appleid.apple.com"]);

      assert.equal((await ask("/.well-known/openid-configuration")).headers.get("x-stand-in"), "first");
      assert.match((await ask("/.well-known/security.txt")).text, /^Contact:/m);

      const big = Buffer.alloc(12 * 1024 * 1024, "a");
      assert.equal((await ask("/api/v1/me/photo", { method: "POST", headers: { "content-type": "image/png" }, body: big })).status, 200, diagnostics());
      assert.equal(first.received.at(-1)!.bytes, big.length);

      const started = Date.now();
      const stream = await fetch(`${origin}/api/v1/events/stream`, { headers: { "accept-encoding": "identity" }, signal: AbortSignal.timeout(20_000) });
      const reader = stream.body!.getReader();
      assert.match(new TextDecoder().decode((await reader.read()).value), /first/);
      assert.ok(Date.now() - started < 1200, "the first event arrives while the stream is open");
      await reader.cancel();

      // The site's own call for a visitor: does "/" have a live session?
      await ask("/", { headers: { cookie: "__Host-sa_session=abc", "x-forwarded-for": "203.0.113.8", "x-accounts-visitor-address": "6.6.6.6" } });
      const own = first.received.findLast(item => item.url === "/v1/session")!;
      assert.equal(own.headers["x-accounts-visitor-address"], "203.0.113.8");
      assert.equal(own.headers["x-accounts-site-key"], SITE_KEY);
    });

    // The same build against another backend, without the key: no rebuild, and no visitor is named.
    await withSite({ SILICON_ACCOUNTS_BACKEND_URL: second.url }, async origin => {
      const response = await fetch(`${origin}/api/v1/meta`, { headers: { "x-forwarded-for": "203.0.113.7", "x-accounts-site-key": "forged", "x-accounts-visitor-address": "6.6.6.6" } });
      assert.equal(response.headers.get("x-stand-in"), "second");
      const call = second.received.at(-1)!;
      assert.equal(call.headers["x-accounts-visitor-address"], undefined);
      assert.equal(call.headers["x-accounts-site-key"], undefined);
    });
  } finally {
    await first.close();
    await second.close();
  }
});
