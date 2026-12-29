#!/usr/bin/env node
// A minimal stand-in for the account site, without its pages. Like the site, it passes no request on
// to accounts-api: pages, apps and the CLI call accounts-api at its own address. It answers only what
// other parties look for at the site's address:
//   /oauth/callback/{google|apple}  → 307 to {backend}/v1/oauth/callback/…, query, method and body
//                                     intact: where Google and Apple send the browser back
//   /.well-known/openid-configuration, /.well-known/oauth-authorization-server
//                                   → the issuer's document, from the site's own template
//                                     (web/lib/server/openid-configuration.json)
//   /.well-known/*                  → 307 to {backend}, same path
// Everything else answers 404 with a short note. scripts/dev.sh --web=proxy and
// scripts/journeys.sh --proxy use it to prove the API works with a separate site, without building
// the site.
//
//   node scripts/dev-proxy.mjs --port 8590 --public http://localhost:8590 --backend http://localhost:8589 [--host 127.0.0.1] [--quiet]

import http from 'node:http';
import { readFileSync } from 'node:fs';

const DOCUMENT = readFileSync(new URL('../web/lib/server/openid-configuration.json', import.meta.url), 'utf8');

function usage(problem) {
  process.stderr.write(
    `error: ${problem}\nhint: node scripts/dev-proxy.mjs --port 8590 --public http://localhost:8590 --backend http://localhost:8589 [--host 127.0.0.1] [--quiet]\n`,
  );
  process.exit(2);
}

const options = { host: '127.0.0.1', port: null, public: null, backend: null, quiet: false };
const args = process.argv.slice(2);
for (let i = 0; i < args.length; i++) {
  const arg = args[i];
  const [name, inline] = arg.includes('=') ? [arg.slice(0, arg.indexOf('=')), arg.slice(arg.indexOf('=') + 1)] : [arg, undefined];
  if (name === '--quiet') {
    options.quiet = true;
    continue;
  }
  if (!['--port', '--public', '--backend', '--host'].includes(name)) usage(`unknown argument "${arg}"`);
  const value = inline ?? args[++i];
  if (value === undefined) usage(`${name} needs a value`);
  options[name.slice(2)] = value;
}
const port = Number(options.port);
if (!Number.isInteger(port) || port < 0 || port > 65535) usage(`--port must be a port number, got "${options.port}"`);
function address(name) {
  try {
    return new URL(options[name] ?? '').origin;
  } catch {
    return usage(`--${name} must be a URL like http://localhost:8589, got "${options[name]}"`);
  }
}
const site = address('public');
const backend = address('backend');

/** What the site answers at `path`: { status, headers, body }. */
function answer(path, search) {
  if (path === '/.well-known/openid-configuration' || path === '/.well-known/oauth-authorization-server') {
    return {
      status: 200,
      headers: { 'Content-Type': 'application/json', 'Access-Control-Allow-Origin': '*' },
      body: DOCUMENT.replaceAll('{site}', site).replaceAll('{backend}', backend),
    };
  }
  const callback = /^\/oauth\/callback\/(?:google|apple)$/.test(path);
  if (callback || (path.startsWith('/.well-known/') && path !== '/.well-known/security.txt')) {
    return { status: 307, headers: { Location: `${backend}${callback ? '/v1' : ''}${path}${search}`, 'Cache-Control': 'no-store' }, body: '' };
  }
  return {
    status: 404,
    headers: { 'Content-Type': 'text/plain; charset=utf-8', 'Cache-Control': 'no-store' },
    body: `Not found: ${path}\n\nThis is scripts/dev-proxy.mjs, a stand-in for the account site without its pages. The API is at ${backend}.\nThe pages are served by the Next.js site (web/): run scripts/dev.sh without --web=proxy.\n`,
  };
}

const server = http.createServer((req, res) => {
  const [path] = (req.url ?? '/').split('?');
  const { status, headers, body } = answer(path, (req.url ?? '/').slice(path.length));
  req.resume();
  res.writeHead(status, headers);
  res.end(body);
  if (!options.quiet) process.stdout.write(`${new Date().toISOString()} ${req.method} ${path} ${status}\n`);
});

server.on('clientError', (error, socket) => {
  if (socket.writable) socket.end('HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n');
});

server.listen(port, options.host, () => {
  const bound = server.address();
  process.stdout.write(`dev-proxy listening on http://${options.host}:${typeof bound === 'object' && bound ? bound.port : port} as ${site} (redirects to ${backend})\n`);
});

let closing = false;
for (const signal of ['SIGINT', 'SIGTERM']) {
  process.on(signal, () => {
    if (closing) process.exit(1);
    closing = true;
    server.close(() => process.exit(0));
    server.closeAllConnections?.();
    setTimeout(() => process.exit(0), 2000).unref();
  });
}
