/**
 * The OpenID Connect discovery document, which clients look for at the issuer, and the issuer is this site's address.
 * The site answers it itself, from openid-configuration.json with the two addresses filled in. The backend answers the
 * same document on its own address; crates/oauth/tests/api/discovery.rs keeps the two identical.
 */
import { ACCOUNTS, accountsBackendUrl, accountsUrl } from "@/lib/endpoints";
import document from "./openid-configuration.json";
import { publicResponse } from "./public-response";

export function openidConfiguration(request: Request): Response {
  // Without a setting: production's address in production (so a preview names no issuer of its own), else this machine's.
  const site = accountsUrl() ?? (process.env.NODE_ENV === "production" ? ACCOUNTS : new URL(request.url).origin);
  const body = JSON.stringify(document).replaceAll("{site}", site).replaceAll("{backend}", accountsBackendUrl());
  return publicResponse(request, body, { type: "application/json", headers: { "Cache-Control": "public, max-age=300" } });
}
