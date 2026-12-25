"""Run deploy/Caddyfile in Caddy with stand-ins for the API, the mail bridge and Vercel, and check who answers what."""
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
COOKIES = '__Host-sa_session=SECRET1; theme=dark; __Host-sa_profile_a-1=SECRET2; sa_session=SECRET3'


def free_port():
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0))
        return s.getsockname()[1]


@unittest.skipUnless(shutil.which('caddy'), 'needs the caddy binary')
class RoutingTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        site, api, mail, pages = (free_port() for _ in range(4))
        block = SOURCE[SOURCE.index('accounts.teamofsilicons.com {'):SOURCE.index('\ndeveloper.accounts.teamofsilicons.com {')]
        block = block.replace('accounts.teamofsilicons.com {', f'http://127.0.0.1:{site} {{', 1)
        for real, stand_in in [('127.0.0.1:8589', api), ('127.0.0.1:18598', mail), ('https://silicon-accounts-web.vercel.app', pages)]:
            assert real in block, real
            block = block.replace(real, ('http://' if real.startswith('https') else '') + f'127.0.0.1:{stand_in}')
        echo = 'respond "{} {{uri}}|{{header.Cookie}}|{{header.Authorization}}|{{header.X-Forwarded-For}}" 200'
        stand_ins = ''.join(f'http://127.0.0.1:{port} {{\n {echo.format(name)}\n}}\n' for name, port in [('api', api), ('mail', mail), ('pages', pages)])
        cls.folder = tempfile.TemporaryDirectory()
        config = Path(cls.folder.name) / 'Caddyfile'
        config.write_text('{\n admin off\n auto_https off\n}\n' + block + '\n' + stand_ins)
        cls.caddy = subprocess.Popen(['caddy', 'run', '--config', str(config), '--adapter', 'caddyfile'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        cls.port = site
        for _ in range(100):
            try:
                socket.create_connection(('127.0.0.1', site), timeout=1).close()
                return
            except OSError:
                time.sleep(0.1)
        raise RuntimeError('Caddy did not start')

    @classmethod
    def tearDownClass(cls):
        cls.caddy.terminate()
        cls.caddy.wait()
        cls.folder.cleanup()

    def get(self, path):
        connection = http.client.HTTPConnection('127.0.0.1', self.port, timeout=10)
        connection.request('GET', path, headers={'Cookie': COOKIES, 'Authorization': 'Bearer SECRET4', 'X-Forwarded-For': '6.6.6.6'})
        response = connection.getresponse()
        body = response.read().decode()
        connection.close()
        return response, body

    def test_api_paths_stay_on_this_server_with_their_credentials(self):
        for path in ['/v1', '/v1/session', '/v1/events/stream', '/v1/oauth/callback/google', '/openapi.json', '/readyz', '/healthz', '/.well-known/jwks.json', '/.well-known/openid-configuration']:
            _, body = self.get(path)
            self.assertEqual(body, f'api {path}|{COOKIES}|Bearer SECRET4|127.0.0.1', path)
        self.assertTrue(self.get('/v1/internal/apps/mail')[1].startswith('mail /v1/internal/apps/mail|'))

    def test_pages_come_from_vercel_without_sign_in_secrets(self):
        for path in ['/sign-in', '/security', '/v1x', '/.well-known/security.txt', '/sdk/v1.js']:
            _, body = self.get(path)
            self.assertTrue(body.startswith(f'pages {path}|__Host-sa_session=1; theme=dark; __Host-sa_profile_a-1=1; sa_session=1||'), body)
        for path in ['/__interface', '/__interface/x']:
            self.assertTrue(self.get(path)[1].startswith(f'pages {path}|||'), path)
        # "/" asks the API whether the session still holds, so it needs the cookies.
        self.assertTrue(self.get('/')[1].startswith(f'pages /|{COOKIES}||'))

    def test_repeated_and_trailing_slashes_redirect(self):
        for path, to in [('/v1/meta/', '/v1/meta'), ('/v1/meta/?a=1&b=2', '/v1/meta?a=1&b=2'), ('/v1/', '/v1'), ('/v1/events/stream/', '/v1/events/stream'),
                         ('/.well-known/openid-configuration/', '/.well-known/openid-configuration'), ('//v1/meta', '/v1/meta'), ('//sign-in?x=//y', '/sign-in?x=//y')]:
            response, _ = self.get(path)
            self.assertEqual((response.status, response.getheader('Location')), (308, to), path)


class FileTests(unittest.TestCase):
    def test_only_the_rust_services_are_local(self):
        self.assertEqual(set(re.findall(r'127\.0\.0\.1:(\d+)', SOURCE)), {'8589', '18598'})


if __name__ == '__main__':
    unittest.main()
