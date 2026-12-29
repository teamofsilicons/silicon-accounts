import assert from "node:assert/strict";
import { test } from "node:test";
import { NextRequest } from "next/server";
// This installed Next release still exports the pre-rename testing helper.
import { unstable_doesMiddlewareMatch } from "next/experimental/testing/server";
import { config, proxy } from "../proxy";
import { developerDocsPath } from "../lib/docs-redirects";
import { developerDocsUrl, ELSEWHERE, SECTIONS } from "../lib/navigation";

const cases = [
  ["/docs", "/docs"],
  ["/docs/", "/docs"],
  ["/docs/start/add-sign-in", "/docs/accounts/start/add-sign-in"],
  ["/docs/reference/api/apps", "/docs/accounts/reference/api/apps"],
  ["/docs/start/app-verification.md", "/docs/accounts/start/app-verification.md"],
  ["/docs/index.md", "/docs/accounts/index.md"],
  ["/docs.md", "/docs/accounts/index.md"],
  ["/docs/no-such-page", "/docs/accounts/no-such-page"],
  ["/docs/search-index.json", "/docs/search-index.json"],
] as const;

test("legacy documentation permanently redirects using the service's developer origin and preserves queries", async () => {
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async input => {
    assert.equal(String(input), "http://localhost:8589/v1/meta");
    return Response.json({ developer_url: "https://developers.example.test/portal/" });
  };
  try {
    for (const [source, destination] of cases) {
      for (const method of ["GET", "HEAD"]) {
        const request = new NextRequest(`https://accounts.example.test${source}?from=old&query=a%2Bb&query=c`, { method });
        const response = await proxy(request);
        assert.equal(response.status, 308, source);
        assert.equal(response.headers.get("location"), `https://developers.example.test/portal${destination}?from=old&query=a%2Bb&query=c`, source);
        assert.equal(response.headers.has("set-cookie"), false);
      }
    }
    const request = new NextRequest("https://accounts.example.test/docs/start/app-verification?return_to=https%3A%2F%2Fevil.invalid", {
      headers: { "x-forwarded-host": "evil.invalid", rsc: "1", "next-router-prefetch": "1" },
    });
    assert.equal((await proxy(request)).headers.get("location"), "https://developers.example.test/portal/docs/accounts/start/app-verification?return_to=https%3A%2F%2Fevil.invalid");
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("prefetch and RSC cannot bypass redirects and render old documentation", () => {
  for (const [source] of cases) {
    for (const headers of [{}, { "next-router-prefetch": "1" }, { purpose: "prefetch", rsc: "1" }]) {
      assert.equal(unstable_doesMiddlewareMatch({ config, nextConfig: {}, url: source, headers }), true, source);
    }
  }
  for (const url of ["/.well-known/security.txt", "/sdk/v1.js", "/_next/static/a.js",
    "/llms.txt", "/llms-full.txt", "/robots.txt", "/sitemap.xml", "/manifest.webmanifest", "/og.png", "/icon.svg", "/icon-512.png", "/icon-maskable-512.png", "/apple-touch-icon.png", "/favicon.ico", "/fonts/bdo-grotesk/BDOGrotesk-DemiBold.woff2"]) {
    assert.equal(unstable_doesMiddlewareMatch({ config, nextConfig: {}, url }), false, url);
  }
  // Pages whose names start like an agent file still get the page headers, and so does /mcp: the site runs no MCP
  // server, so it is an ordinary unknown path (the 404 page).
  for (const url of ["/", "/llms-guide", "/mcp", "/apps", "/sign-in"]) assert.equal(unstable_doesMiddlewareMatch({ config, nextConfig: {}, url }), true, url);
});

test("the site serves its own llms.txt and llms-full.txt: no redirect to the developer site", async () => {
  for (const path of ["/llms.txt", "/llms-full.txt"]) assert.equal(developerDocsPath(path), null, path);
});

test("\"/\" is the public landing, and the account site for a browser that says it is signed in", async () => {
  const originalFetch = globalThis.fetch;
  let asked = 0;
  globalThis.fetch = async () => {
    asked += 1;
    return new Response("{}");
  };
  const surface = (response: Response) => response.headers.get("x-middleware-request-x-sa-surface");
  const rewrite = (response: Response) => response.headers.get("x-middleware-rewrite");
  const home = (cookie: string) => proxy(new NextRequest("https://accounts.example.test/", { headers: { cookie } }));
  try {
    const landing = await proxy(new NextRequest("https://accounts.example.test/?ref=x"));
    assert.equal(surface(landing), "public");
    assert.equal(rewrite(landing), "https://accounts.example.test/landing?ref=x");
    const direct = await proxy(new NextRequest("https://accounts.example.test/landing?ref=x"));
    assert.equal(direct.status, 308);
    assert.equal(direct.headers.get("location"), "https://accounts.example.test/?ref=x");
    const hinted = await home("other=1; sa_signed_in=1");
    assert.equal(surface(hinted), "site");
    assert.equal(rewrite(hinted), null);
    // Only the hint counts: not a cleared one, and not the session cookies themselves.
    for (const cookie of ["sa_signed_in=", "sa_signed_in=0", "xsa_signed_in=1", "sa_session=x", "__Host-sa_session=x"]) assert.equal(surface(await home(cookie)), "public", cookie);
    assert.equal(surface(await proxy(new NextRequest("https://accounts.example.test/embed/v1/buttons"))), "embed");
    assert.equal(asked, 0, "the site never asks the API who a visitor is");
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("account and hosted sign-in routes retain their CSP response without a docs redirect", async () => {
  for (const path of ["/", "/apps", "/settings", "/sign-in", "/authorize", "/device", "/documentation", "/docs-other"]) {
    assert.equal(developerDocsPath(path), null);
    const response = await proxy(new NextRequest(`https://accounts.example.test${path}`));
    assert.equal(response.status, 200, path);
    assert.equal(response.headers.has("location"), false, path);
    assert.match(response.headers.get("content-security-policy") ?? "", /script-src 'self' 'nonce-/);
  }
});

test("site navigation links directly to shared documentation on the configured developer site", () => {
  // The other sites are not dock sections: the dock holds only this site's pages.
  assert.equal(SECTIONS.some(section => /^https?:/.test(section.href)), false);
  const docs = ELSEWHERE.find(site => site.key === "docs");
  const developer = ELSEWHERE.find(site => site.key === "developer");
  assert.ok(docs && developer);
  assert.equal(docs.href("http://localhost:8600"), "http://localhost:8600/docs");
  assert.equal(developer.href("http://localhost:8600"), "http://localhost:8600");
  assert.equal(developerDocsUrl("https://developers.example.test/portal/"), "https://developers.example.test/portal/docs");
  assert.equal(developerDocsUrl(), "https://developers.teamofsilicons.com/docs");
});
