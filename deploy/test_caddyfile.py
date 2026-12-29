"""Run deploy/Caddyfile in Caddy with stand-ins for the API and the mail bridge, and check who answers what."""
import http.client
from pathlib import Path
import re
import shutil
import socket
import subprocess
import tempfile
import time
import unittest

SOURCE = Path(__file__).with_name('Caddyfile').read_text()
MOVING = Path(__file__).with_name('Caddyfile.move').read_text()
COOKIES = '__Host-sa_session=SECRET1; theme=dark; __Host-sa_profile_a-1=SECRET2; sa_session=SECRET3'


def free_port():
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0))
        return s.getsockname()[1]


def site_block(source, address):
    """One site's block, from its address to the brace that closes it."""
    begin = source.index(f'\n{address} {{')
    return source[begin:source.index('\n}\n', begin) + 3]


def start(address, block, stand_ins):
    """Runs one site block of a Caddyfile in Caddy. `stand_ins` maps each real upstream to a name that echoes requests."""
    site = free_port()
    block = block.replace(f'\n{address} {{', f'\nhttp://127.0.0.1:{site} {{', 1)
    echoes = ''
    for real, name in stand_ins.items():
        assert real in block, real
        port = free_port()
        block = block.replace(real, f'http://127.0.0.1:{port}' if real.startswith('https://') else f'127.0.0.1:{port}')
        echoes += f'http://127.0.0.1:{port} {{\n respond "{name} {{uri}}|{{header.Cookie}}|{{header.Authorization}}|{{header.X-Forwarded-For}}|{{header.X-Accounts-Visitor-Address}}|{{header.X-Accounts-Site-Key}}" 200\n}}\n'
    folder = tempfile.TemporaryDirectory()
    config = Path(folder.name) / 'Caddyfile'
    config.write_text('{\n admin off\n auto_https off\n}\n' + block + '\n' + echoes)
    caddy = subprocess.Popen(['caddy', 'run', '--config', str(config), '--adapter', 'caddyfile'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(100):
        try:
            socket.create_connection(('127.0.0.1', site), timeout=1).close()
            return caddy, site, folder
        except OSError:
            time.sleep(0.1)
    caddy.terminate()
    raise RuntimeError('Caddy did not start')


class Running:
    @classmethod
    def tearDownClass(cls):
        cls.caddy.terminate()
        cls.caddy.wait()
        cls.folder.cleanup()

    def get(self, path):
        connection = http.client.HTTPConnection('127.0.0.1', self.port, timeout=10)
        connection.request('GET', path, headers={'Cookie': COOKIES, 'Authorization': 'Bearer SECRET4', 'X-Forwarded-For': '6.6.6.6', 'X-Accounts-Visitor-Address': '203.0.113.7', 'X-Accounts-Site-Key': 'SECRET5'})
        response = connection.getresponse()
        body = response.read().decode()
        connection.close()
        return response, body


@unittest.skipUnless(shutil.which('caddy'), 'needs the caddy binary')
class RoutingTests(Running, unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.caddy, cls.port, cls.folder = start('backend.accounts.teamofsilicons.com', site_block(SOURCE, 'backend.accounts.teamofsilicons.com'),
                                                {'127.0.0.1:8589': 'api', '127.0.0.1:18598': 'mail'})

    def test_every_path_is_the_api(self):
        for path in ['/v1', '/v1/session', '/v1/events/stream', '/v1/oauth/callback/google', '/openapi.json', '/readyz', '/healthz',
                     '/.well-known/jwks.json', '/.well-known/openid-configuration', '/', '/sign-in', '/sdk/v1.js']:
            _, body = self.get(path)
            self.assertEqual(body, f'api {path}|{COOKIES}|Bearer SECRET4|127.0.0.1|203.0.113.7|SECRET5', path)

    def test_mail_goes_to_the_bridge(self):
        self.assertTrue(self.get('/v1/internal/apps/mail')[1].startswith('mail /v1/internal/apps/mail|'))

    def test_no_page_address_is_answered_here(self):
        self.assertNotIn('vercel', SOURCE.split('\n{\n', 1)[1])
        self.assertNotRegex(SOURCE, r'(?m)^accounts\.teamofsilicons\.com')

    def test_repeated_and_trailing_slashes_redirect(self):
        for path, to in [('/v1/meta/', '/v1/meta'), ('/v1/meta/?a=1&b=2', '/v1/meta?a=1&b=2'), ('/v1/', '/v1'), ('/v1/events/stream/', '/v1/events/stream'),
                         ('/.well-known/openid-configuration/', '/.well-known/openid-configuration'), ('//v1/meta', '/v1/meta'), ('//sign-in?x=//y', '/sign-in?x=//y')]:
            response, _ = self.get(path)
            self.assertEqual((response.status, response.getheader('Location')), (308, to), path)


@unittest.skipUnless(shutil.which('caddy'), 'needs the caddy binary')
class MovingTests(Running, unittest.TestCase):
    """Caddyfile.move, for someone whose DNS still sends accounts.teamofsilicons.com to this host."""
    @classmethod
    def setUpClass(cls):
        cls.caddy, cls.port, cls.folder = start('accounts.teamofsilicons.com', site_block(MOVING, 'accounts.teamofsilicons.com'),
                                                {'127.0.0.1:8589': 'api', '127.0.0.1:18598': 'mail', 'https://silicon-accounts-web.vercel.app': 'site'})

    def test_the_pages_calls_reach_the_api_whole(self):
        for path, there in [('/api/v1/session', '/v1/session'), ('/api/v1/auth/start?x=1', '/v1/auth/start?x=1'), ('/v1/me', '/v1/me'),
                            ('/oauth/callback/apple', '/v1/oauth/callback/apple'), ('/.well-known/openid-configuration', '/.well-known/openid-configuration')]:
            self.assertTrue(self.get(path)[1].startswith(f'api {there}|{COOKIES}|Bearer SECRET4|127.0.0.1|'), path)

    def test_old_provider_callback_paths_are_gone(self):
        for path in ['/v1/oauth/callback/google', '/api/v1/oauth/callback/google']:
            self.assertEqual(self.get(path)[0].status, 404, path)

    def test_pages_come_from_the_site_without_cookie_values(self):
        for path in ['/sign-in', '/security', '/.well-known/security.txt']:
            _, body = self.get(path)
            self.assertTrue(body.startswith(f'site {path}|'), path)
            for secret in ['SECRET1', 'SECRET2', 'SECRET3', 'SECRET4']:
                self.assertNotIn(secret, body, path)


class FileTests(unittest.TestCase):
    def test_the_backend_is_the_same_while_dns_moves(self):
        address = 'backend.accounts.teamofsilicons.com'
        self.assertEqual(site_block(MOVING, address), site_block(SOURCE, address))

    def test_only_the_rust_services_are_local(self):
        self.assertEqual(set(re.findall(r'127\.0\.0\.1:(\d+)', SOURCE)), {'8589', '18598'})


if __name__ == '__main__':
    unittest.main()
