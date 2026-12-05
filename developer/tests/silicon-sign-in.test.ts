import assert from "node:assert/strict";
import { afterEach, beforeEach, test } from "node:test";
import { NextRequest } from "next/server";
import { applyTestEnv, json, mockFetch, tokenBody } from "./refresh-test-env";

const ORIGIN = "https://developers.example";
let restore = () => {};
beforeEach(() => applyTestEnv({ DEVELOPER_PUBLIC_URL: ORIGIN }));
afterEach(() => restore());

function post(form: Record<string, string>, origin = ORIGIN) {
  return new NextRequest(`${ORIGIN}/auth/silicon`, {
    method: "POST",
    body: new URLSearchParams(form).toString(),
    headers: { origin, "content-type": "application/x-www-form-urlencoded" },
  });
}

async function send(form: Record<string, string>, origin?: string) {
  const { POST } = await import("../app/auth/silicon/route");
  return POST(post(form, origin));
}

test("a Silicon's short-lived token becomes a developer-site session", async () => {
  const fetched = mockFetch(() => json(200, tokenBody(1, { kind: "silicon", id: "si:agent" })));
  restore = fetched.restore;
  const response = await send({ slt: " slt_abc-DEF_123 ", return_to: "/apps/agentkit" });
  assert.equal(response.status, 303);
  assert.equal(response.headers.get("location"), `${ORIGIN}/apps/agentkit`);
  assert.match(response.headers.get("set-cookie") ?? "", /sa_dev_session=/);
  assert.equal(fetched.calls.length, 1);
  assert.equal(fetched.calls[0].url, "http://127.0.0.1:9589/v1/oauth/token");
  const form = new URLSearchParams(String(fetched.calls[0].init.body));
  assert.equal(form.get("grant_type"), "urn:silicon:params:oauth:grant-type:slt");
  assert.equal(form.get("slt"), "slt_abc-DEF_123");
  assert.equal(form.get("client_id"), "developer");
  assert.equal(form.get("client_secret"), null);
});

test("refusals land on the sign-in page with fixed codes, and only a real token is sent", async () => {
  const fetched = mockFetch(() => json(400, { error: "invalid_grant", error_description: "used" }));
  restore = fetched.restore;
  const cases: Array<[Record<string, string>, string | undefined, string]> = [
    [{ slt: "slt_used", return_to: "/apps" }, undefined, "slt_refused"],
    [{ slt: "stk-0123456789ab" }, undefined, "stk_pasted"],
    [{ slt: "hello" }, undefined, "slt_invalid"],
    [{ slt: "slt_fine" }, "https://evil.example", "cross_site_request"],
  ];
  for (const [form, origin, code] of cases) {
    const location = new URL((await send(form, origin)).headers.get("location") ?? "");
    assert.equal(location.pathname, "/sign-in");
    assert.equal(location.searchParams.get("error"), code);
  }
  assert.equal(fetched.calls.length, 1, "only the well-formed same-origin token reached Silicon Accounts");
});
