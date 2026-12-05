#!/usr/bin/env python3
"""Apply the Silicon sign-in for the developer platform: an API and Developer overlay on the live release.

Run only from an archive whose checksum has already been verified. manifest.json pins the prior release, the schema
version (unchanged: no migration) and every file of the overlay. Based on passkeys-cutover.py and web-cutover.py:
bin/accounts-api and developer/ are replaced (the previous Developer build's static files are kept for open tabs);
the migration binaries, web/, Node, Caddy, /etc/accounts and the accounts-* units are kept and hash-checked. A verified
database backup is uploaded first. Only accounts-api and accounts-developer restart. Rollback: point `current` at
`previous-release` and restart both units.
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
import urllib.parse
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
    link = root / 'current.devsil-next'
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


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def post(url, form, headers=None):
    request = urllib.request.Request(url, data=urllib.parse.urlencode(form).encode(), method='POST',
                                     headers={'Content-Type': 'application/x-www-form-urlencoded', **(headers or {})})
    try:
        with urllib.request.build_opener(NoRedirect).open(request, timeout=10) as response:
            return response.status, dict(response.headers), response.read()
    except urllib.error.HTTPError as error:
        return error.code, dict(error.headers), error.read()


def new_behaviour():
    # The API takes the developer platform's short-lived tokens: an unknown one is invalid_grant, no longer
    # unauthorized_client.
    status, _, body = post('http://127.0.0.1:8589/v1/oauth/token',
                           {'grant_type': 'urn:silicon:params:oauth:grant-type:slt', 'slt': 'slt_cutover_probe',
                            'client_id': 'developer'})
    assert status == 400 and json.loads(body).get('error') == 'invalid_grant', ('API', status, body[:300])
    # The developer site exchanges it and lands on its sign-in page with a fixed code.
    origin = manifest['developer_origin']
    status, headers, _ = post('http://127.0.0.1:8600/auth/silicon', {'slt': 'slt_cutover_probe', 'return_to': '/apps'},
                              {'Origin': origin, 'Sec-Fetch-Site': 'same-origin',
                               'X-Forwarded-For': '127.0.0.1'})
    location = headers.get('Location') or headers.get('location') or ''
    assert status == 303 and 'error=slt_refused' in location, ('Developer', status, location)
    with urllib.request.urlopen('http://127.0.0.1:8600/sign-in', timeout=10) as response:
        assert b'Signing in as a Silicon' in response.read(), 'Developer sign-in page lacks the Silicon section'


HEALTH = ('http://127.0.0.1:8589/readyz', 'http://127.0.0.1:8590/v1/meta', 'http://127.0.0.1:8590/',
          'http://127.0.0.1:8600/auth/session')
UNITS = ('accounts-api', 'accounts-developer')

assert os.geteuid() == 0
stage = Path(__file__).resolve().parent
manifest = json.loads((stage / 'manifest.json').read_text())
assert files(stage / 'overlay') == manifest['files'], 'Overlay differs from manifest'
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
shutil.rmtree(release / 'developer')
shutil.copytree(stage / 'overlay/developer', release / 'developer', symlinks=True)
# Open tabs still ask for the previous build's chunks: keep the ones the new build doesn't have.
old, new = baseline / 'developer/.next/static', release / 'developer/.next/static'
kept = 0
for path in old.rglob('*'):
    target = new / path.relative_to(old)
    if path.is_file() and not target.exists():
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(path, target)
        kept += 1
shutil.copy2(stage / 'overlay/bin/accounts-api', release / 'bin/accounts-api')
(release / 'bin/accounts-api').chmod(0o755)
run('chmod', '-R', 'a+rX', str(release))
for name, expected in manifest['files'].items():
    p = release / name
    actual = 'link:' + os.readlink(p) if p.is_symlink() else sha(p)
    assert actual == expected, 'Release copy changed: ' + name
# Everything else is the baseline's, byte for byte (build.json is rewritten below).
outside = lambda tree: {k: v for k, v in tree.items()
                        if not k.startswith('developer/') and k not in ('bin/accounts-api', 'build.json')}
assert outside(files(release)) == outside(files(baseline)), 'Release differs from the baseline outside the overlay'

stamp = datetime.datetime.now(datetime.timezone.utc).strftime('%Y%m%dT%H%M%SZ')
backup = Path('/var/lib/accounts/backups') / ('predeploy-developer-silicons-' + stamp + '.dump')
with backup.open('xb') as stream:
    run('runuser', '-u', 'postgres', '--', 'pg_dump', '-Fc', 'silicon_accounts', stdout=stream)
backup.chmod(0o600)
run('pg_restore', '--list', str(backup), stdout=subprocess.DEVNULL)
backup_key = 'backups/' + backup.name
run('aws', 's3', 'cp', str(backup), 's3://' + manifest['bucket'] + '/' + backup_key, '--only-show-errors')
print('Backup verified and uploaded:', backup_key, flush=True)

try:
    build = json.loads((baseline / 'build.json').read_text())
    build.update(revision=manifest['revision'], baseline_release=baseline.name, accounts_revision=manifest['revision'],
                 developer_revision=manifest['revision'])
    build.setdefault('binaries', {})['accounts-api'] = sha(release / 'bin/accounts-api')
    build['developer_silicons'] = {'source': manifest['revision'], 'baseline_release': baseline.name,
                                   'developer_build_id': manifest['developer_build_id'],
                                   'prior_static_files_kept': kept}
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
receipt = {key: manifest[key] for key in ('release', 'revision', 'baseline', 'bucket', 'developer_build_id')}
receipt.update(schema_version=int(manifest['schema']), backup_key=backup_key, backup_sha256=sha(backup),
               api_sha256=sha(release / 'bin/accounts-api'), prior_static_files_kept=kept,
               unchanged_outside_overlay=True, unchanged_configuration=True, restarted_units=list(UNITS),
               new_behaviour_checked=True, cutover_seconds=cutover_seconds, health='passed',
               verified_at=datetime.datetime.now(datetime.timezone.utc).isoformat())
(Path('/var/lib/accounts') / ('developer-silicons-release-' + stamp + '.json')).write_text(
    json.dumps(receipt, indent=2) + '\n')
print(json.dumps(receipt, indent=2), flush=True)
