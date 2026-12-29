#!/usr/bin/env python3
"""Apply the app-Silicons release: an API overlay on the live release.

Run only from an archive whose checksum has already been verified. manifest.json pins the prior release, the live
API's hash, the schema version (unchanged: no migration) and the overlay's one file. Based on
identity-providers-cutover.py: only bin/accounts-api is replaced; the migration binaries, web/, developer/, Node,
Caddy, /etc/accounts and the accounts-* units are kept and hash-checked. A verified database backup is uploaded
first. Only accounts-api restarts. Rollback: point `current` at `previous-release` and restart accounts-api.
"""
import datetime
import hashlib
import json
import os
from pathlib import Path
import shutil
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
    link = root / 'current.app-silicons-next'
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


def new_behaviour():
    # The new route asks for app credentials (404 route_not_found on the old API), on the API and through the
    # account site's proxy, and the API's own description lists it.
    for base in ('http://127.0.0.1:8589', 'http://127.0.0.1:8590'):
        status, body = get(base + '/v1/accounts/0199aaaa-0000-7000-8000-000000000000/silicons')
        assert status == 401 and json.loads(body)['error']['code'] == 'app_credentials_required', (base, status,
                                                                                                  body[:300])
        status, body = get(base + '/v1/openapi.json')
        assert status == 200 and '/v1/accounts/{uuid}/silicons' in json.loads(body)['paths'], (base, 'openapi',
                                                                                               status)
        # What was there before still is.
        status, body = get(base + '/v1/accounts/0199aaaa-0000-7000-8000-000000000000')
        assert status == 401 and json.loads(body)['error']['code'] == 'unauthenticated', (base, 'lookup', status,
                                                                                         body[:300])
        for path in ('/.well-known/openid-configuration', '/.well-known/jwks.json', '/v1/capabilities',
                     '/v1/federation/providers'):
            status, body = get(base + path)
            assert status == 200, (base, path, status, body[:300])


HEALTH = ('http://127.0.0.1:8589/readyz', 'http://127.0.0.1:8590/v1/meta', 'http://127.0.0.1:8590/')
UNITS = ('accounts-api',)

assert os.geteuid() == 0
stage = Path(__file__).resolve().parent
manifest = json.loads((stage / 'manifest.json').read_text())
assert files(stage / 'overlay') == manifest['files'], 'Overlay differs from manifest'
assert set(manifest['files']) == {'bin/accounts-api'}, 'This release replaces the API binary only'
root = Path('/opt/accounts')
baseline = (root / 'current').resolve()
assert baseline.name == manifest['baseline'], 'Production changed; rebase the release'
assert sha(baseline / 'bin/accounts-api') == manifest['baseline_api_sha256'], 'Live API changed; rebase the release'
assert schema() == manifest['schema'], 'Schema changed; rebase the release'
config_paths = list(Path('/etc/accounts').glob('*')) + list(Path('/etc/systemd/system').glob('accounts-*.service'))
config_hashes = {str(p): sha(p) for p in config_paths if p.is_file()}
release = root / 'releases' / manifest['release']
assert not release.exists(), 'Never overwrite an immutable release'
run('cp', '-a', '--', str(baseline), str(release))
shutil.copy2(stage / 'overlay/bin/accounts-api', release / 'bin/accounts-api')
(release / 'bin/accounts-api').chmod(0o755)
assert sha(release / 'bin/accounts-api') == manifest['files']['bin/accounts-api'], 'Release copy changed'
assert sha(baseline / 'bin/accounts-api') == manifest['baseline_api_sha256'], 'The baseline was written to'
# Everything else is the baseline's, byte for byte (build.json is rewritten below).
outside = lambda tree: {k: v for k, v in tree.items() if k not in ('bin/accounts-api', 'build.json')}
assert outside(files(release)) == outside(files(baseline)), 'Release differs from the baseline outside the overlay'

stamp = datetime.datetime.now(datetime.timezone.utc).strftime('%Y%m%dT%H%M%SZ')
backup = Path('/var/lib/accounts/backups') / ('predeploy-app-silicons-' + stamp + '.dump')
with backup.open('xb') as stream:
    run('runuser', '-u', 'postgres', '--', 'pg_dump', '-Fc', 'silicon_accounts', stdout=stream)
backup.chmod(0o600)
run('pg_restore', '--list', str(backup), stdout=subprocess.DEVNULL)
backup_key = 'backups/' + backup.name
run('aws', 's3', 'cp', str(backup), 's3://' + manifest['bucket'] + '/' + backup_key, '--only-show-errors')
print('Backup verified and uploaded:', backup_key, flush=True)

try:
    build = json.loads((baseline / 'build.json').read_text())
    build.update(revision=manifest['revision'], baseline_release=baseline.name, accounts_revision=manifest['revision'])
    build.setdefault('binaries', {})['accounts-api'] = sha(release / 'bin/accounts-api')
    build['app_silicons'] = {'source': manifest['revision'], 'baseline_release': baseline.name}
    (release / 'build.json').write_text(json.dumps(build, indent=2) + '\n')
    (release / 'build.json').chmod(0o644)
    started = time.monotonic()
    switch(release)
    run('systemctl', 'restart', *UNITS)
    for url in HEALTH:
        healthy(url)
    new_behaviour()
    cutover_seconds = round(time.monotonic() - started, 1)
    assert all(sha(Path(path)) == digest for path, digest in config_hashes.items()), 'Runtime configuration changed'
    assert schema() == manifest['schema']
except Exception:
    switch(baseline)
    run('systemctl', 'restart', *UNITS)
    for url in HEALTH:
        healthy(url)
    raise
# previous-release is a symlink to the release a rollback restores.
link = root / 'previous-release.next'
link.unlink(missing_ok=True)
link.symlink_to(baseline)
os.replace(link, root / 'previous-release')
receipt = {key: manifest[key] for key in ('release', 'revision', 'baseline', 'bucket')}
receipt.update(schema_version=int(manifest['schema']), backup_key=backup_key, backup_sha256=sha(backup),
               api_sha256=sha(release / 'bin/accounts-api'), unchanged_outside_overlay=True,
               unchanged_configuration=True, restarted_units=list(UNITS), new_behaviour_checked=True,
               cutover_seconds=cutover_seconds, health='passed',
               verified_at=datetime.datetime.now(datetime.timezone.utc).isoformat())
(Path('/var/lib/accounts') / ('app-silicons-release-' + stamp + '.json')).write_text(
    json.dumps(receipt, indent=2) + '\n')
print(json.dumps(receipt, indent=2), flush=True)
