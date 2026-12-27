# Only while DNS moves accounts.teamofsilicons.com from this host to Vercel. Both addresses are answered here:
# backend.accounts as in Caddyfile, and accounts as before the move, so people whose DNS still names this host can sign in.
# Pack it with `python3 deploy/package.py --while-dns-moves`. When the move is done, install Caddyfile and delete this file.
{
	email lords@teamofsilicons.com
}
backend.accounts.teamofsilicons.com {
	# Repeated or trailing slashes are redirected, never answered as another address.
	@doubled expression `{http.request.uri.path}.contains("//")`
	handle @doubled {
		route {
			uri path_regexp //+ /
			redir {uri} 308
		}
	}
	@apiTrailing path_regexp apiTrailing ^(/(?:v1|\.well-known)(?:/.*)?)/$
	handle @apiTrailing {
		route {
			uri strip_suffix /
			redir {uri} 308
		}
	}
	# Apps mail bridge 82c621d.
	handle /v1/internal/apps/mail {
		reverse_proxy 127.0.0.1:18598 {
			header_up X-Forwarded-For {remote_host}
		}
	}
	# The event stream is flushed as it is written: Server-Sent Events must not wait in a buffer.
	handle /v1/events/stream {
		reverse_proxy 127.0.0.1:8589 {
			header_up X-Forwarded-For {remote_host}
			flush_interval -1
		}
	}
	# Everything else is the API, which answers unknown paths with a JSON 404. The caller's address is the one that
	# connected; for visitors of the account site, the API takes the address the site names (ACCOUNTS_SITE_KEY).
	handle {
		encode {
			gzip
			minimum_length 1024
		}
		reverse_proxy 127.0.0.1:8589 {
			header_up X-Forwarded-For {remote_host}
		}
	}
}

accounts.teamofsilicons.com {
	# Repeated or trailing slashes are redirected, as the Next.js site in front of the API did.
	@doubled expression `{http.request.uri.path}.contains("//")`
	handle @doubled {
		route {
			uri path_regexp //+ /
			redir {uri} 308
		}
	}
	@apiTrailing path_regexp apiTrailing ^(/(?:v1|oauth/callback|\.well-known)(?:/.*)?)/$
	handle @apiTrailing {
		route {
			uri strip_suffix /
			redir {uri} 308
		}
	}
	# Apps mail bridge 82c621d, keep other requests on hosted sign-in.
	handle /v1/internal/apps/mail {
		reverse_proxy 127.0.0.1:18598 {
			header_up X-Forwarded-For {remote_host}
		}
	}
	@readiness path /readyz /healthz
	handle @readiness {
		reverse_proxy 127.0.0.1:8589
	}
	# The event stream goes straight to the API and is flushed as it is written (Server-Sent
	# Events must not wait in a buffer); the OpenAPI document lives on the API too.
	@api_direct path /v1/events/stream /openapi.json
	handle @api_direct {
		reverse_proxy 127.0.0.1:8589 {
			header_up X-Forwarded-For {remote_host}
			flush_interval -1
		}
	}
	# The API. Sign-in, tokens and every product's calls never leave this server.
	@old_provider_callbacks path /v1/oauth/callback /v1/oauth/callback/* /api/v1/oauth/callback /api/v1/oauth/callback/*
	handle @old_provider_callbacks {
		respond 404
	}
	@api {
		path /v1 /v1/* /.well-known/*
		not path /.well-known/security.txt
	}
	handle @api {
		encode {
			gzip
			minimum_length 1024
		}
		reverse_proxy 127.0.0.1:8589 {
			header_up X-Forwarded-For {remote_host}
		}
	}
	# The new pages call /api/v1/*. Those calls are answered here: through Vercel they would arrive without the sign-in
	# cookies' values (see below), and every visitor would share this host's address.
	@page_calls path /api/v1/*
	handle @page_calls {
		uri strip_prefix /api
		reverse_proxy 127.0.0.1:8589 {
			header_up X-Forwarded-For {remote_host}
		}
	}
	# Provider callbacks have an unversioned public address. Forward them to the versioned API route.
	@provider_callbacks path /oauth/callback/*
	handle @provider_callbacks {
		rewrite * /v1{uri}
		reverse_proxy 127.0.0.1:8589 {
			header_up X-Forwarded-For {remote_host}
		}
	}
	# The pages: Vercel project silicon-accounts-web (deploy/README.md, "Front ends on Vercel").
	# Only "/" checks the session on the server, so only it is sent the sign-in cookies. Every other page needs just
	# their names (is someone signed in?): the values stay here. The design preview gets no cookies at all.
	@preview path /__interface /__interface/*
	handle @preview {
		reverse_proxy https://silicon-accounts-web.vercel.app {
			header_up Host {upstream_hostport}
			header_up -Cookie
			header_up -Authorization
			header_down Strict-Transport-Security "max-age=63072000; includeSubDomains"
			transport http {
				dial_timeout 5s
				response_header_timeout 60s
				keepalive 2m
			}
		}
	}
	@home path /
	handle @home {
		reverse_proxy https://silicon-accounts-web.vercel.app {
			header_up Host {upstream_hostport}
			header_up -Authorization
			header_down Strict-Transport-Security "max-age=63072000; includeSubDomains"
			transport http {
				dial_timeout 5s
				response_header_timeout 60s
				keepalive 2m
			}
		}
	}
	handle {
		reverse_proxy https://silicon-accounts-web.vercel.app {
			header_up Host {upstream_hostport}
			header_up Cookie "((?:__Host-)?sa_[A-Za-z0-9_-]+)=[^;]*" "$1=1"
			header_up -Authorization
			header_down Strict-Transport-Security "max-age=63072000; includeSubDomains"
			transport http {
				dial_timeout 5s
				response_header_timeout 60s
				keepalive 2m
			}
		}
	}
}

developer.accounts.teamofsilicons.com {
	redir https://developers.teamofsilicons.com{uri} permanent
}
