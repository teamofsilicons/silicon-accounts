#!/usr/bin/env python3
"""Install a checksummed Accounts release on its dedicated AL2023 host (root via SSM)."""
import argparse, hashlib, json, os, pathlib, pwd, re, shutil, subprocess, tarfile, time, urllib.request, urllib.parse
P=pathlib.Path

def run(*cmd, **kw):
    return subprocess.run(cmd, check=True, **kw)

def write(path, data, mode=0o644):
    path=P(path);path.parent.mkdir(parents=True,exist_ok=True);path.write_text(data);path.chmod(mode)

def env(path, values):
    # systemd EnvironmentFile double-quoted escaping (including literal PEM backslashes).
    def quote(v):
        assert '\n' not in v and '\r' not in v and '\0' not in v
        return '"'+v.replace('\\','\\\\').replace('"','\\"')+'"'
    write(path,''.join(k+'='+quote(str(v))+'\n' for k,v in values.items()),0o600)

# Keys accounts-api no longer reads: telemetry, the built site, and the old names of other apps' addresses.
RETIRED=('ACCOUNTS_TELEMETRY_ENABLED','ACCOUNTS_TELEMETRY_TABLE_KEY','ACCOUNTS_WEB_DIST','ACCOUNTS_DEVELOPER_URL','ACCOUNTS_SILICON_APPS_URL','ACCOUNTS_ORGANIZATIONS_URL','ACCOUNTS_TING_URL')
# Where apps answer and have their pages (.env.example); the same names in every Silicon app.
ADDRESS=re.compile(r'SILICON_[A-Z]+(_BACKEND)?_URL')

def api_environment(secret):
    # Every ACCOUNTS_* key and app address of the secret except the retired ones, which never reach the host.
    for k in sorted(k for k in secret if k in RETIRED):print('Skipping retired '+k+'; remove it from the secret')
    return {k:v for k,v in secret.items() if (k.startswith('ACCOUNTS_') or ADDRESS.fullmatch(k)) and k not in RETIRED}

def healthy(url):
    for _ in range(45):
        try:
            with urllib.request.urlopen(url,timeout=3) as r:
                if r.status==200:return
        except Exception:pass
        time.sleep(2)
    raise RuntimeError('Readiness failed: '+url)

def prepare_release(archive, release):
    # A configuration-only reapply must never rewrite a running executable.
    # Verify every bundled file/link before reusing the immutable release.
    existing=release.exists() and any(release.iterdir())
    with tarfile.open(archive) as bundle:
        if existing:
            for member in bundle.getmembers():
                destination=release/member.name
                if member.isdir():
                    valid=destination.is_dir() and not destination.is_symlink()
                elif member.issym():
                    valid=destination.is_symlink() and os.readlink(destination)==member.linkname
                elif member.isfile():
                    valid=destination.is_file() and not destination.is_symlink()
                    if valid:
                        with bundle.extractfile(member) as source, destination.open('rb') as target:
                            def digest(stream):
                                h=hashlib.sha256()
                                for block in iter(lambda:stream.read(1024*1024),b''):h.update(block)
                                return h.digest()
                            valid=digest(source)==digest(target)
                else:
                    valid=False
                if not valid:raise ValueError('Existing release differs from verified archive: '+member.name)
        else:
            release.mkdir(parents=True,exist_ok=True)
            bundle.extractall(release,filter='data')

a=argparse.ArgumentParser();a.add_argument('--archive',required=True);a.add_argument('--sha256',required=True);a.add_argument('--revision',required=True);a.add_argument('--secret',required=True);a.add_argument('--bucket',required=True);a.add_argument('--region',default='us-east-2');a=a.parse_args()
assert os.geteuid()==0
os.umask(0o077)
assert hashlib.sha256(P(a.archive).read_bytes()).hexdigest()==a.sha256
run('cloud-init','status','--wait')
release=P('/opt/accounts/releases')/a.revision
prepare_release(a.archive,release)
run('chmod','-R','a+rX',str(release))
run('chmod','755','/opt/accounts','/opt/accounts/releases')
for user in ['accounts','accounts-caddy']:
    try:pwd.getpwnam(user)
    except KeyError:run('useradd','--system','--home-dir','/var/lib/'+user,'--create-home','--shell','/sbin/nologin',user)
# Secret retrieval output stays private; never place credentials in SSM command text or logs.
s=json.loads(json.loads(subprocess.check_output(['aws','secretsmanager','get-secret-value','--region',a.region,'--secret-id',a.secret]))['SecretString'])
run('install','-d','-m','700','/etc/accounts')
api=api_environment(s)
# One process has this whole server for itself. The defaults are for small copies that share a database.
api.setdefault('ACCOUNTS_DATABASE_MAX_CONNECTIONS','32');api.setdefault('ACCOUNTS_SERVER_THREADS',str(max(2,os.cpu_count() or 2)))
env('/etc/accounts/api.env',api)
if not P('/var/lib/pgsql/data/PG_VERSION').exists():run('postgresql-setup','--initdb')
hba=P('/var/lib/pgsql/data/pg_hba.conf')
hba.write_text('local all all peer\nhost all all 127.0.0.1/32 scram-sha-256\nhost all all ::1/128 scram-sha-256\n');hba.chmod(0o600)
run('systemctl','enable','--now','postgresql');run('systemctl','reload','postgresql')
def sql(query):
    return run('runuser','-u','postgres','--','psql','-v','ON_ERROR_STOP=1','-At',input=query,text=True,capture_output=True).stdout.strip()
def role_sql(url):
    # sqlx percent-decodes the URL password, so the role must get the decoded one.
    return "CREATE ROLE accounts LOGIN PASSWORD '"+urllib.parse.unquote(urllib.parse.urlparse(url).password).replace("'","''")+"'"
if sql("SELECT 1 FROM pg_roles WHERE rolname='accounts'")!='1':sql(role_sql(s['ACCOUNTS_DATABASE_URL']))
if sql("SELECT 1 FROM pg_database WHERE datname='silicon_accounts'")!='1':run('runuser','-u','postgres','--','createdb','-O','accounts','silicon_accounts')
# A pre-migration copy is retained outside the release directory.
backup=P('/var/lib/accounts/backups');backup.mkdir(parents=True,exist_ok=True);backup.chmod(0o700)
stamp=time.strftime('%Y%m%dT%H%M%SZ',time.gmtime())
with (backup/(stamp+'.dump')).open('wb') as f:run('runuser','-u','postgres','--','pg_dump','-Fc','silicon_accounts',stdout=f)
run('aws','s3','cp',str(backup/(stamp+'.dump')),'s3://'+a.bucket+'/backups/predeploy-'+stamp+'.dump','--only-show-errors')
run(str(release/'bin/accounts-migrate'),env=dict(os.environ,**api))
previous=P('/opt/accounts/current')
if previous.is_symlink():write('/opt/accounts/previous-release',str(previous.resolve())+'\n',0o600)
P('/opt/accounts/current.next').unlink(missing_ok=True);P('/opt/accounts/current.next').symlink_to(release);os.replace('/opt/accounts/current.next',previous)
write('/etc/systemd/system/accounts-api.service','''[Unit]
Description=Silicon Accounts api
After=network-online.target postgresql.service
Wants=network-online.target
[Service]
User=accounts
Group=accounts
WorkingDirectory=/opt/accounts/current
EnvironmentFile=/etc/accounts/api.env
ExecStart=/opt/accounts/current/bin/accounts-api
Restart=on-failure
RestartSec=3
TimeoutStopSec=45
NoNewPrivileges=true
PrivateTmp=true
ProtectHome=true
ProtectSystem=strict
UMask=0077
[Install]
WantedBy=multi-user.target
''')
shutil.copyfile(release/'Caddyfile','/etc/accounts/Caddyfile')
# Give Caddy access only to its non-secret configuration, not the API's env files.
run('install','-d','-m','755','/etc/accounts-caddy')
shutil.copyfile('/etc/accounts/Caddyfile','/etc/accounts-caddy/Caddyfile');P('/etc/accounts-caddy/Caddyfile').chmod(0o644)
write('/etc/systemd/system/accounts-caddy.service','''[Unit]
Description=Silicon Accounts HTTPS
After=network-online.target
Wants=network-online.target
[Service]
User=accounts-caddy
Group=accounts-caddy
Environment=HOME=/var/lib/accounts-caddy
ExecStart=/opt/accounts/current/bin/caddy run --config /etc/accounts-caddy/Caddyfile --adapter caddyfile
ExecReload=/opt/accounts/current/bin/caddy reload --config /etc/accounts-caddy/Caddyfile --adapter caddyfile
Restart=on-failure
AmbientCapabilities=CAP_NET_BIND_SERVICE
CapabilityBoundingSet=CAP_NET_BIND_SERVICE
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=strict
ReadWritePaths=/var/lib/accounts-caddy
[Install]
WantedBy=multi-user.target
''')
write('/usr/local/sbin/accounts-backup',f'''#!/bin/bash
set -euo pipefail
umask 077
stamp=$(date -u +%Y%m%dT%H%M%SZ)
file=/var/lib/accounts/backups/$stamp.dump
runuser -u postgres -- pg_dump -Fc silicon_accounts > "$file"
aws s3 cp "$file" s3://{a.bucket}/backups/$stamp.dump --only-show-errors
find /var/lib/accounts/backups -name '*.dump' -mtime +3 -delete
''',0o700)
write('/etc/systemd/system/accounts-backup.service','[Unit]\nDescription=Accounts PostgreSQL backup\n[Service]\nType=oneshot\nExecStart=/usr/local/sbin/accounts-backup\n')
write('/etc/systemd/system/accounts-backup.timer','[Unit]\nDescription=Hourly Accounts backup\n[Timer]\nOnCalendar=hourly\nPersistent=true\nRandomizedDelaySec=300\n[Install]\nWantedBy=timers.target\n')
run('systemctl','daemon-reload')
run('systemctl','enable','accounts-api');run('systemctl','restart','accounts-api')
healthy('http://127.0.0.1:8589/readyz')
run(str(release/'bin/caddy'),'validate','--config','/etc/accounts-caddy/Caddyfile','--adapter','caddyfile')
run('systemctl','enable','--now','accounts-caddy','accounts-backup.timer')
run('systemctl','restart','accounts-caddy')
print('Accounts installed; local API readiness passed. The pages come from Vercel (deploy/README.md).')
