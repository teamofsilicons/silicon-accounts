/**
 * POST /auth/silicon (form: slt, return_to): signs a Silicon in to the developer site. Silicons never use sign-in pages:
 * the Silicon gets a short-lived token for the first-party app `developer` (`silicon-accounts login --app developer`),
 * and this server exchanges it (grant_type=slt, client_id=developer, no secret) and seals the tokens into the session
 * cookie, exactly like /auth/callback does with a Carbon's code. Same-origin only (CSRF guard: no signing a browser in
 * as someone else's Silicon from another site).
 *
 * Failures land on /sign-in?error=<code> with fixed words per code, like the callback's.
 */
import { NextResponse, type NextRequest } from "next/server";
import { developerPublicUrl } from "@/lib/server/config";
import { clientHeaders, exchangeSlt, safeReturnPath, sameOriginProblem, writeSession } from "@/lib/server/session";

export const dynamic = "force-dynamic";

/** Errors that say what went wrong on our side; any other answer means the token itself was refused. */
const PASSED_ON = new Set(["api_unreachable", "server_error", "temporarily_unavailable", "session_storage_unavailable"]);

function redirect(path: string): NextResponse {
  const response = NextResponse.redirect(`${developerPublicUrl()}${path}`, 303);
  response.headers.set("Cache-Control", "no-store");
  return response;
}

function failed(code: string, back: string): NextResponse {
  return redirect(`/sign-in?${new URLSearchParams({ error: code, return_to: back }).toString()}`);
}

export async function POST(request: NextRequest) {
  // shortcut: reads the whole body before capping it; Caddy's request limit bounds it in production.
  const form = new URLSearchParams((await request.text()).slice(0, 4096));
  const back = safeReturnPath(form.get("return_to"));
  if (sameOriginProblem(request)) return failed("cross_site_request", back);
  const slt = (form.get("slt") ?? "").trim();
  // An STK is the Silicon's password: never send it anywhere from here.
  if (/^stk-/i.test(slt)) return failed("stk_pasted", back);
  if (!/^slt_[A-Za-z0-9_-]{1,256}$/.test(slt)) return failed("slt_invalid", back);

  const result = await exchangeSlt(slt, clientHeaders(request));
  if (!result.ok) {
    console.warn(`developer site: a Silicon's short-lived token exchange failed: ${result.status} ${result.error}`);
    return failed(PASSED_ON.has(result.error) ? result.error : "slt_refused", back);
  }
  const response = redirect(back);
  writeSession(response, result.session);
  return response;
}
