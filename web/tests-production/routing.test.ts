import assert from "node:assert/strict";
import { test } from "node:test";
import { spawn } from "node:child_process";
import { cpSync } from "node:fs";
import { createServer } from "node:net";
import { once } from "node:events";
import { join } from "node:path";

/**
 * The deployed entry point (`.next/standalone/server.js`) behind Caddy's HTTPS forwarding headers: internal rewrites,
 * like the signed-out `/` to `/landing`, must stay on the local listener. `next start` doesn't show the bug this guards.
 * It also checks that /mcp is gone (404: the site runs no MCP server). Run after `pnpm build` with
 * `pnpm test:production-routing`.
 */
test("standalone routing stays internal behind Caddy HTTPS forwarding", { timeout: 60_000 }, async () => {
  const reservation = createServer();
  reservation.listen(0, "127.0.0.1");
  await once(reservation, "listening");
  const port = (reservation.address() as { port: number }).port;
  await new Promise<void>((resolve, reject) => reservation.close(error => (error ? reject(error) : resolve())));
  const standalone = join(process.cwd(), ".next/standalone");
  cpSync("public", join(standalone, "public"), { recursive: true });
  cpSync(".next/static", join(standalone, ".next/static"), { recursive: true });
  const server = spawn(process.execPath, [join(standalone, "server.js")], {
    cwd: standalone,
    env: { ...process.env, NODE_ENV: "production", PORT: String(port), HOSTNAME: "127.0.0.1", ACCOUNTS_PUBLIC_URL: "https://accounts.teamofsilicons.com" },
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
    for (const forwarded of [false, true]) {
      const headers: Record<string, string> = forwarded
        ? { Host: "accounts.teamofsilicons.com", "X-Forwarded-Host": "accounts.teamofsilicons.com", "X-Forwarded-Proto": "https" }
        : {};
      const home = await fetch(`${origin}/`, { headers, signal: AbortSignal.timeout(10_000) });
      const body = await home.text();
      assert.equal(home.status, 200, `signed-out / forwarded=${forwarded}: ${diagnostics}`);
      assert.match(body, /<main/, "the landing renders on the server");
      assert.doesNotMatch(body, /modelContext|webmcp/i, "the landing registers no tools in the browser");
      assert.match(home.headers.get("x-middleware-rewrite") ?? "/", /^\//, "internal rewrites stay relative");
      for (const path of ["/llms.txt", "/robots.txt", "/sitemap.xml", "/.well-known/security.txt", "/sign-in"]) {
        const response = await fetch(`${origin}${path}`, { headers, signal: AbortSignal.timeout(10_000) });
        assert.equal(response.status, 200, `${path} forwarded=${forwarded}: ${diagnostics}`);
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
        assert.equal(response.status, 404, `${method} /mcp forwarded=${forwarded}: ${diagnostics}`);
        assert.doesNotMatch(text, /"jsonrpc"/, `${method} /mcp answers no JSON-RPC`);
      }
    }
  } finally {
    server.kill("SIGTERM");
    await once(server, "exit");
  }
});
