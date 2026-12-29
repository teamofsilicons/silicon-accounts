/** GET /.well-known/openid-configuration (OpenID Connect discovery): lib/server/openid-configuration.ts. */
import { openidConfiguration } from "@/lib/server/openid-configuration";

export const dynamic = "force-dynamic";

export const GET = (request: Request) => openidConfiguration(request);
export const HEAD = GET;
