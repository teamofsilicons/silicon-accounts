#!/usr/bin/env python3
"""Package the tested ARM64 binaries, Caddy and its configuration. The front ends are built by Vercel."""
from pathlib import Path
import hashlib,json,shutil,subprocess,sys,tarfile
# --while-dns-moves packs Caddyfile.move, which answers on both addresses (deploy/README.md, "Moving the pages").
options=sys.argv[1:]
if options not in ([],['--while-dns-moves']):sys.exit('usage: python3 deploy/package.py [--while-dns-moves]')
routing='deploy/Caddyfile.move' if options else 'deploy/Caddyfile'
p=Path('.dev/production');bundle=p/'bundle';bundle.mkdir(exist_ok=True);(bundle/'bin').mkdir(exist_ok=True)
for binary in ['accounts-api','accounts-migrate','accounts-migrate-uuids']:
    shutil.copy2(Path('target/aarch64-unknown-linux-gnu/release')/binary,bundle/'bin'/binary)
# A bundle folder left by an older release may still hold the sites and Node.
for old in ['web','developer','node']:shutil.rmtree(bundle/old,ignore_errors=True)
with tarfile.open(p/'caddy_2.11.7_linux_arm64.tar.gz') as t:t.extract('caddy',bundle/'bin',filter='data')
shutil.copy2('deploy/install.py',bundle/'install.py');shutil.copy2(routing,bundle/'Caddyfile')
rev=subprocess.check_output(['git','rev-parse','HEAD'],text=True).strip()
(bundle/'build.json').write_text(json.dumps({'revision':rev,'architecture':'aarch64','caddy':'v2.11.7'}))
archive=p/(rev+'.tar.gz')
with tarfile.open(archive,'w:gz',dereference=False) as t:
    for path in bundle.iterdir():t.add(path,arcname=path.name)
sha=hashlib.sha256(archive.read_bytes()).hexdigest()
(p/'release.json').write_text(json.dumps({'revision':rev,'sha256':sha,'archive':str(archive)}))
print('Bundle ready:',archive.stat().st_size,'bytes; routing:',routing,'; sha256:',sha)
