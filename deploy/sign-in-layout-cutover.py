#!/usr/bin/env python3
"""Deploy the sign-in layout and provider fallback with schema 46 unchanged.

Run the checksum-verified archive under the hosted release lock. The temporary
web build points to a second copy of the same API with background jobs disabled.
Caddy can serve this pair while the regular services drain and restart.
"""
import datetime
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import time
import urllib.error
import urllib.request


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def sha(path):
    digest = hashlib.sha256()
    with path.open('rb') as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b''):
            digest.update(block)
    return digest.hexdigest()


def files(root):
    return {str(p.relative_to(root)): ('link:' + os.readlink(p) if p.is_symlink() else sha(p))
            for p in sorted(root.rglob('*')) if p.is_symlink() or p.is_file()}


def schema():
    return run('runuser', '-u', 'postgres', '--', 'psql', '-d', 'silicon_accounts', '-v', 'ON_ERROR_STOP=1', '-At',
               input='select max(version) from _sqlx_migrations where success', text=True,
               capture_output=True).stdout.strip()


def switch(path):
    link = root / 'current.signin-next'
    link.unlink(missing_ok=True)
    link.symlink_to(path)
    os.replace(link, root / 'current')


def healthy(url):
    for _ in range(45):
        try:
            with urllib.request.urlopen(url, timeout=3) as response:
                if response.status == 200:
                    return
        except Exception:
            pass
        time.sleep(1)
    raise RuntimeError('Readiness failed: ' + url)


def get(url):
    try:
        with urllib.request.urlopen(url, timeout=10) as response:
            return response.status, response.read()
    except urllib.error.HTTPError as error:
        return error.code, error.read()


def check_web(port):
    base = 'http://127.0.0.1:%d' % port
    for path in ('/v1/meta', '/', '/sign-in', '/device', '/interface-authorize'):
        healthy(base + path)
    status, body = get(base + '/api/v1/oauth/callback/google')
    assert status == 400 and b'main>a{flex:none' in body and b'id="callback-error"' in body
    for name in ('sdk/v1.js', 'sdk/signin-v1.woff2', manifest['motion_chunk']):
        path = name.replace('.next/static/', '_next/static/')
        status, body = get(base + '/' + path)
        assert status == 200 and hashlib.sha256(body).hexdigest() == manifest['files']['web/' + (
            name if name.startswith('.next/') else 'public/' + name)], 'Incorrect asset: ' + name


HEALTH = ('http://127.0.0.1:8589/readyz', 'http://127.0.0.1:8590/v1/meta', 'http://127.0.0.1:8590/',
          'http://127.0.0.1:8600/auth/session')
UNITS = ('accounts-api', 'accounts-web')

SCHEMA = '46'
API_PORT, WEB_PORT = 18589, 18590
CADDY = Path('/etc/accounts-caddy/Caddyfile')
BINARIES = ('bin/accounts-api',)


def running_proxy():
    with urllib.request.urlopen('http://127.0.0.1:2019/config/', timeout=5) as response:
        return json.load(response)


def adapt(path):
    return json.loads(run(str(root / 'current/bin/caddy'), 'adapt', '--adapter', 'caddyfile',
                          '--config', str(path), capture_output=True).stdout)


def proxy_file():
    # The temporary file never replaces the boot configuration. Reject an unexpected route table.
    config = CADDY.read_text()
    for primary, warm, count in ((8589, API_PORT, 2), (8590, WEB_PORT, 1)):
        address = 'reverse_proxy 127.0.0.1:' + str(primary)
        assert config.count(address) == count
        config = config.replace(address, 'reverse_proxy 127.0.0.1:' + str(warm))
    path = stage / 'Caddyfile'
    path.write_text(config)
    assert json.dumps(adapt(path), sort_keys=True) == (json.dumps(adapt(CADDY), sort_keys=True)
        .replace('127.0.0.1:8589', '127.0.0.1:' + str(API_PORT))
        .replace('127.0.0.1:8590', '127.0.0.1:' + str(WEB_PORT)))
    return path


def reload_proxy(before, after):
    assert running_proxy() == adapt(before), 'Proxy changed during release'
    run(str(root / 'current/bin/caddy'), 'reload', '--config', str(after), '--adapter', 'caddyfile',
        capture_output=True, timeout=60)
    assert running_proxy() == adapt(after), 'Proxy did not load the expected upstreams'


def check_public():
    # Pin the connection to this machine while checking the normal TLS hostname.
    host = 'accounts.teamofsilicons.com'
    for path in ('/readyz', '/v1/meta', '/sign-in', '/interface-authorize'):
        output = run('curl', '--silent', '--show-error', '--fail', '--noproxy', '*', '--max-time', '12',
                     '--resolve', host + ':443:127.0.0.1', '--output', '/dev/null', '--write-out', '%{http_code}',
                     'https://' + host + path, capture_output=True)
        assert output.stdout == b'200', 'HTTPS check failed at ' + path


def start_warm(service, user, *args):
    unit = 'accounts-' + service + '-layout-' + stamp
    run('systemd-run', '--unit', unit, '--collect', '--quiet', '--property=User=' + user,
        '--property=EnvironmentFile=/etc/accounts/' + service + '.env', '--property=WorkingDirectory=' + str(release),
        '--property=NoNewPrivileges=yes', '--property=PrivateTmp=yes', '--property=ProtectHome=yes',
        '--property=ProtectSystem=strict', '--property=UMask=0077', '--property=Restart=on-failure',
        '--property=RestartSec=1', '--property=TimeoutStopSec=45', '/usr/bin/env', *args)
    transient.append(unit)


def restart(path):
    switch(path)
    run('systemctl', 'restart', *UNITS)
    for url in HEALTH:
        healthy(url)


if not __debug__ or os.geteuid() != 0:
    raise RuntimeError('Run as root with assertions enabled')
stage = Path(__file__).resolve().parent
manifest = json.loads((stage / 'manifest.json').read_text())
assert files(stage / 'overlay') == manifest['files'], 'Overlay differs from manifest'
root = Path('/opt/accounts')
baseline = (root / 'current').resolve()
assert baseline.name == manifest['baseline'], 'Production changed; rebase the release'
assert sha(baseline / 'bin/accounts-api') == manifest['baseline_api_sha256'], 'Live API changed; rebase the release'
assert schema() == SCHEMA, 'Schema changed; rebase the release'
assert (baseline / 'web/.next/BUILD_ID').read_text().strip() == manifest['baseline_web_build_id']
assert set(name for name in manifest['files'] if not name.startswith('web/')) == set(BINARIES)
assert (stage / 'overlay/web/.next/BUILD_ID').read_text().strip() == manifest['web_build_id']
assert b'data-recipient' in (stage / 'overlay/web' / manifest['motion_chunk']).read_bytes()
config_paths = [CADDY] + list(Path('/etc/accounts').glob('*')) + list(Path('/etc/systemd/system').glob('accounts-*.service'))
config_hashes = {str(p): sha(p) for p in config_paths if p.is_file()}
release = root / 'releases' / manifest['release']
assert not release.exists(), 'Never overwrite an immutable release'
assert files(stage / 'warm') == manifest['warm_files']
assert running_proxy() == adapt(CADDY), 'Live Caddy configuration differs from disk'
assert all(run('systemctl', 'is-active', '--quiet', unit).returncode == 0 for unit in UNITS)
for port in (API_PORT, WEB_PORT):
    with socket.socket() as probe:
        probe.bind(('127.0.0.1', port))
run('cp', '-a', '--', str(baseline), str(release))
shutil.rmtree(release / 'web')
shutil.copytree(stage / 'overlay/web', release / 'web', symlinks=True)
# A temporary Next build has its own BUILD_ID. Its client chunks must match the permanent build.
for file in (stage / 'warm/.next/static').rglob('*'):
    if file.is_file():
        target = release / 'web' / file.relative_to(stage / 'warm')
        assert not target.exists()
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(file, target)
# Open tabs still ask for the previous builds' chunks: keep the ones the new build doesn't have.
old, new = baseline / 'web/.next/static', release / 'web/.next/static'
kept = 0
for path in old.rglob('*'):
    target = new / path.relative_to(old)
    if path.is_file() and not target.exists():
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(path, target)
        kept += 1
for name in BINARIES:
    shutil.copy2(stage / 'overlay' / name, release / name)
    (release / name).chmod(0o755)
run('chmod', '-R', 'a+rX', str(release))
for name, expected in manifest['files'].items():
    p = release / name
    actual = 'link:' + os.readlink(p) if p.is_symlink() else sha(p)
    assert actual == expected, 'Release copy changed: ' + name
# Everything else is the baseline's, byte for byte (build.json is rewritten below).
outside = lambda tree: {k: v for k, v in tree.items()
                        if not k.startswith('web/') and k not in BINARIES and k != 'build.json'}
assert outside(files(release)) == outside(files(baseline)), 'Release differs from the baseline outside the overlay'
assert sha(baseline / 'bin/accounts-api') == manifest['baseline_api_sha256']

stamp = datetime.datetime.now(datetime.timezone.utc).strftime('%Y%m%dT%H%M%SZ')
backup = Path('/var/lib/accounts/backups') / ('predeploy-sign-in-layout-' + stamp + '.dump')
with backup.open('xb') as stream:
    run('runuser', '-u', 'postgres', '--', 'pg_dump', '-Fc', 'silicon_accounts', stdout=stream)
backup.chmod(0o600)
run('pg_restore', '--list', str(backup), stdout=subprocess.DEVNULL)
backup_key = 'backups/' + backup.name
run('aws', 's3', 'cp', str(backup), 's3://' + manifest['bucket'] + '/' + backup_key, '--only-show-errors')
print('Backup verified and uploaded:', backup_key, flush=True)

# Keep the warm build out of the release. Only files that differ from the permanent
# build travel in warm/. Both builds use the same client chunks and public files.
temporary = root / ('warm-sign-in-' + stamp)
shutil.copytree(release / 'web', temporary, symlinks=True)
shutil.copytree(stage / 'warm', temporary, dirs_exist_ok=True)
run('chmod', '-R', 'a+rX', str(temporary))
for name, expected in manifest['warm_files'].items():
    assert sha(temporary / name) == expected
assert (temporary / '.next/BUILD_ID').read_text().strip() == manifest['warm_web_build_id']
bridge = proxy_file()
transient = []
try:
    start_warm('api', 'accounts', 'ACCOUNTS_BIND_ADDR=127.0.0.1:' + str(API_PORT),
               'ACCOUNTS_WORKER_ENABLED=false', str(release / 'bin/accounts-api'))
    healthy('http://127.0.0.1:%d/readyz' % API_PORT)
    start_warm('web', 'accounts-web', 'PORT=' + str(WEB_PORT), 'HOSTNAME=127.0.0.1',
               'ACCOUNTS_API_URL=http://127.0.0.1:' + str(API_PORT),
               str(release / 'node/bin/node'), str(temporary / 'server.js'))
    check_web(WEB_PORT)
    check_public()
    print('Staged API, web and public TLS checks passed', flush=True)
    build = json.loads((baseline / 'build.json').read_text())
    build.update(revision=manifest['revision'], baseline_release=baseline.name, web_revision=manifest['revision'],
                 api_revision=manifest['revision'])
    build['sign_in_layout'] = {'source': manifest['revision'], 'baseline_release': baseline.name,
                               'web_build_id': manifest['web_build_id'], 'prior_static_files_kept': kept}
    (release / 'build.json').write_text(json.dumps(build, indent=2) + '\n')
    (release / 'build.json').chmod(0o644)
    assert (root / 'current').resolve() == baseline and schema() == SCHEMA
    started = time.monotonic()
    reload_proxy(CADDY, bridge)
    try:
        check_public()
        time.sleep(4)
        assert running_proxy() == adapt(bridge)
        print('Warm pair serving, switching primary services', flush=True)
        restart(release)
        check_web(8590)
        assert all(sha(Path(path)) == digest for path, digest in config_hashes.items()), 'Runtime configuration changed'
        assert schema() == SCHEMA
        reload_proxy(bridge, CADDY)
        check_public()
    except Exception:
        if (root / 'current').resolve() == release:
            if running_proxy() == adapt(CADDY):
                reload_proxy(CADDY, bridge)
            restart(baseline)
        if running_proxy() == adapt(bridge):
            reload_proxy(bridge, CADDY)
        raise
    cutover_seconds = round(time.monotonic() - started, 1)
    print('Primary services healthy, proxy restored', flush=True)
finally:
    # If the primary pair cannot be restored, leave the working route and units intact.
    if running_proxy() == adapt(CADDY):
        if transient:
            time.sleep(5)
            run('systemctl', 'stop', *transient)
        shutil.rmtree(temporary)
    else:
        print('Temporary services retained. Check proxy and service health before stopping them.', flush=True)

# previous-release is a symlink to the release a rollback restores.
link = root / 'previous-release.next'
link.unlink(missing_ok=True)
link.symlink_to(baseline)
os.replace(link, root / 'previous-release')
receipt = {key: manifest[key] for key in ('release', 'revision', 'baseline', 'bucket', 'web_build_id')}
receipt.update(schema_version=int(SCHEMA), backup_key=backup_key, backup_sha256=sha(backup),
               api_sha256=sha(release / 'bin/accounts-api'), prior_static_files_kept=kept,
               unchanged_outside_overlay=True, unchanged_configuration=True, loopback_preflight=[API_PORT, WEB_PORT],
               proxy_restored=True, warm_web_build_id=manifest['warm_web_build_id'],
               restarted_units=list(UNITS), served_assets_verified=True, cutover_seconds=cutover_seconds,
               health='passed', verified_at=datetime.datetime.now(datetime.timezone.utc).isoformat())
(Path('/var/lib/accounts') / ('sign-in-layout-release-' + stamp + '.json')).write_text(
    json.dumps(receipt, indent=2) + '\n')
print(json.dumps(receipt, indent=2), flush=True)
