/** Same-origin author proxy. The sealed Accounts session stays on the server. */
import { NextRequest, NextResponse } from "next/server";
import { cellsApiUrl, interfaceCellsEnabled } from "@/lib/server/config";
import { cellsProxyRoute, cellsUploadPart, cellsFunctionBody, cellsFunctionInvocation, cellsBackupDownload, isInterfaceCellRoute } from "@/lib/server/cells-routes";
import { actionForAppsRefusal, signInStateAtAccounts } from "@/lib/server/apps-refusal";
import { clearSession, clientHeaders, errorBody, readSession, refreshSession, sameOriginProblem, writeSession } from "@/lib/server/session";

import { cellsBody, CellsBodyLimit } from "@/lib/server/cells-body";

export const dynamic = "force-dynamic";
function json(status: number, body: unknown): NextResponse {
  const response = NextResponse.json(body, {status});
  response.headers.set("cache-control", "no-store");
  response.headers.set("x-content-type-options", "nosniff");
  return response;
}
function signedOut(clear = false): NextResponse {
  const response = json(401, errorBody("signed_out", "Sign in to the developer site to manage cells.", "Use Silicon Accounts to sign in."));
  if (clear) clearSession(response);
  return response;
}
async function handle(request: NextRequest): Promise<NextResponse> {
  const raw = request.nextUrl.pathname.slice("/api/cells/".length);
  const path = cellsProxyRoute(raw, request.method);
  if (!path) return json(404, errorBody("not_proxied", "This Cells route is not part of the developer author interface.", "Use the cell management pages."));
  const problem = sameOriginProblem(request);
  if (problem) return json(403, errorBody("cross_site_request", problem, "Use the developer site's own pages."));
  if (isInterfaceCellRoute(path) && !interfaceCellsEnabled()) return json(503, errorBody("interface_cell_unavailable", "Cell sign-in for interfaces is temporarily unavailable.", "Use Silicon Accounts sign-in directly while this integration is unavailable."));
  let session = readSession(request);
  if (!session) return signedOut();
  let rotated = false;
  const finish = (response: NextResponse) => {
    if (rotated && session) writeSession(response, session);
    return response;
  };
  const headers = clientHeaders(request);
  const refresh = async (force = false): Promise<NextResponse | null> => {
    const result = await refreshSession(session!, headers, force);
    if (result.ok) { rotated = session?.rt !== result.session.rt; session = result.session; return null; }
    if (result.error !== "invalid_grant") {
      return json(503, errorBody("refresh_failed", "Silicon Accounts could not refresh this sign-in.", "Try again in a moment."));
    }
    return signedOut(true);
  };
  {
    const failure = await refresh();
    if (failure) return failure;
  }
  const streaming = cellsUploadPart(path, request.method);
  const functionBody = cellsFunctionBody(path, request.method);
  const tooLarge = () => finish(json(413, errorBody("body_too_large", streaming ? "The file part exceeds 1 GiB." : `The request exceeds ${functionBody ? 2 : 1} MiB.`, functionBody ? "A function bundle or invocation can contain at most 1 MiB of decoded bytes." : "Use the upload’s returned part size, or split a bulk request.")));
  let prepared: Awaited<ReturnType<typeof cellsBody>>;
  try { prepared = await cellsBody(request, streaming, functionBody); }
  catch (error) {
    return error instanceof CellsBodyLimit ? tooLarge() : finish(json(400, errorBody("body_interrupted", "The request body was interrupted.", "Retry with the same operation key or upload part.")));
  }
  const call = async () => {
    const outgoing = new Headers(headers);
    outgoing.set("authorization", `Bearer ${session!.at}`);
    for (const name of ["accept", "content-type", "idempotency-key", "range", "if-range", "if-none-match"]) {
      const value = request.headers.get(name);
      if (value) outgoing.set(name, value);
    }
    const init: RequestInit & {duplex?: "half"} = {
      method: request.method, headers: outgoing, body: prepared.body,
      redirect: "manual", cache: "no-store", signal: AbortSignal.any([request.signal, AbortSignal.timeout(cellsBackupDownload(path,request.method) || streaming || path.includes("/storage-api/object/") ? 1_800_000 : cellsFunctionInvocation(path,request.method) ? 310_000 : 120_000)]),
    };
    if (streaming) init.duplex = "half";
    return fetch(`${cellsApiUrl()}/${path}${request.nextUrl.search}`, init);
  };
  try {
    let upstream = await call();
    if (upstream.status === 401) {
      await upstream.body?.cancel();
      const state = await signInStateAtAccounts(session.at, headers);
      const action = actionForAppsRefusal(state, rotated);
      if (action === "signed_out") return signedOut(true);
      if (action === "refresh") {
        const failure = await refresh(true);
        if (failure) return failure;
        if (streaming) return finish(json(503, errorBody("upload_retry", "Your sign-in was refreshed. Resume this upload to send the part again.", "Keep the same file and upload reservation.")));
        upstream = await call();
      }
      if (upstream.status === 401) return finish(json(502, errorBody("cells_rejected_sign_in", "Cells could not verify your developer sign-in.", "Your developer sign-in is retained. Try again when Cells is available.")));
    }
    if (upstream.status >= 300 && upstream.status < 400 && upstream.status !== 304) return finish(json(502, errorBody("unexpected_redirect", "Cells returned an unexpected redirect.", "Check the Cells API address.")));
    const response = new NextResponse([204, 304].includes(upstream.status) || request.method === "HEAD" ? null : upstream.body, {status: upstream.status});
    for (const name of ["content-type", "retry-after", "x-request-id", "content-length", "content-range", "accept-ranges", "etag", "content-security-policy", "referrer-policy"]) {
      const value = upstream.headers.get(name);
      if (value && !(name === "content-length" && upstream.headers.has("content-encoding"))) response.headers.set(name, value);
    }
    if (path.includes("/storage-api/object/") && upstream.ok) {
      response.headers.set("content-disposition", `attachment; filename*=UTF-8''${encodeURIComponent(decodeURIComponent(path.split("/").at(-1) ?? "download"))}`);
    }
    if(cellsBackupDownload(path,request.method)&&upstream.ok){
      const parts=path.split("/");
      response.headers.set("content-disposition",`attachment; filename="${parts[2]}-${parts[4]}.dump"`);
      response.headers.set("referrer-policy","no-referrer");
      const hash=upstream.headers.get("x-content-sha256");
      if(hash&&/^[a-f0-9]{64}$/u.test(hash))response.headers.set("x-content-sha256",hash);
    }
    response.headers.set("cache-control", "no-store");
    response.headers.set("x-content-type-options", "nosniff");
    return finish(response);
  } catch {
    if (prepared.oversized()) return tooLarge();
    return finish(json(502, errorBody("api_unreachable", "The developer site could not reach Silicon Cells.", "Try again in a moment. Keep the same operation key when retrying a change.")));
  }
}
export const GET = handle;
export const HEAD = handle;
export const POST = handle;
export const PUT = handle;
export const PATCH = handle;
export const DELETE = handle;
