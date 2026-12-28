/** GET /.well-known/oauth-authorization-server (RFC 8414: the same document, under the name OAuth clients that don't speak OpenID Connect look for): lib/server/openid-configuration.ts. */
import { openidConfiguration } from "@/lib/server/openid-configuration";

export const dynamic = "force-dynamic";

export const GET = (request: Request) => openidConfiguration(request);
export const HEAD = GET;
