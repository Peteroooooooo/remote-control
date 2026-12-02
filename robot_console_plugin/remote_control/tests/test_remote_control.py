"""Offline tests of the remote_control plugin: parsers, request guard, routes (fake ctx + fake executables) and the
job worker. No network, no Windows: tests/fake_bin stands in for remote-control.exe and powershell.exe.

Run in WSL with the console venv:  ~/venvs/console/bin/python -m pytest -p no:anyio remote_control/tests -q
"""
import asyncio
import importlib
import importlib.util
import json
import os
import shutil
import stat
import sys
from types import SimpleNamespace
from unittest.mock import AsyncMock

import pytest
import yaml
from fastapi import APIRouter, FastAPI, HTTPException

PLUGIN_DIR = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FAKE_BIN = os.path.join(PLUGIN_DIR, 'tests', 'fake_bin')   # copied as remote-control.exe / powershell.exe
sys.path.insert(0, os.path.dirname(PLUGIN_DIR))

backend = importlib.import_module('remote_control.backend')
rcwin = importlib.import_module('remote_control.backend.rcwin')

ME = 'b' * 64
PHONE = 'f' * 64
PC = 'c' * 64
API = '/api/ext/remote_control'


# ---------------------------------------------------------------- fixtures

class FakeJobs:
    def __init__(self):
        self.records = []

    def submit(self, kind, params, title='', target='', script='worker.py'):
        rec = {'id': f'job{len(self.records)}', 'kind': kind, 'title': title, 'target': target, 'state': 'queued',
               'params': params}
        self.records.append(rec)
        return rec

    def list(self, kind=None):
        return [r for r in self.records if kind is None or r['kind'] == kind]


class FakeLog:
    def __init__(self):
        self.lines = []

    def info(self, msg):
        self.lines.append(('info', msg))

    def warn(self, msg):
        self.lines.append(('warn', msg))

    def error(self, msg):
        self.lines.append(('error', msg))


class FakeCtx:
    def __init__(self, data_dir, settings):
        self.id = 'remote_control'
        self.dir = PLUGIN_DIR
        self.data_dir = str(data_dir)
        self.router = APIRouter()
        self.values = settings
        self.jobs = FakeJobs()
        self.log = FakeLog()

    def settings(self):
        return dict(self.values)

    def error(self, status, code, **params):
        return HTTPException(status, {'code': f'plugin.remote_control.{code}', 'params': params})


class Response:
    def __init__(self, status_code, body):
        self.status_code = status_code
        self._body = body

    def json(self):
        return json.loads(self._body or b'null')


class AsgiClient:
    """Minimal HTTP client over ASGI (the console venv has no httpx, so no TestClient)."""

    def __init__(self, app, client, host='localhost:8000'):
        self.app = app
        self.client = client
        self.host = host

    async def _call(self, method, path, body, headers):
        path, _, query = path.partition('?')
        data = json.dumps(body).encode() if body is not None else b''
        hdrs = [(b'host', self.host.encode())]
        if body is not None:
            hdrs.append((b'content-type', b'application/json'))
        extra = {k.lower(): v for k, v in (headers or {}).items()}
        if 'host' in extra:
            hdrs = [h for h in hdrs if h[0] != b'host']
        hdrs += [(k.encode(), v.encode()) for k, v in extra.items()]
        scope = {'type': 'http', 'asgi': {'version': '3.0'}, 'http_version': '1.1', 'method': method,
                 'scheme': 'http', 'path': path, 'raw_path': path.encode(), 'query_string': query.encode(),
                 'root_path': '', 'headers': hdrs, 'client': self.client, 'server': ('testserver', 80)}
        sent = []
        out = {'status': 500, 'body': b''}

        async def receive():
            if sent:
                return {'type': 'http.disconnect'}
            sent.append(True)
            return {'type': 'http.request', 'body': data, 'more_body': False}

        async def send(message):
            if message['type'] == 'http.response.start':
                out['status'] = message['status']
            elif message['type'] == 'http.response.body':
                out['body'] += message.get('body', b'')

        await self.app(scope, receive, send)
        return Response(out['status'], out['body'])

    def request(self, method, path, json=None, headers=None):
        return asyncio.run(self._call(method, path, json, headers))

    def get(self, path, **kw):
        return self.request('GET', path, **kw)

    def post(self, path, **kw):
        return self.request('POST', path, **kw)

    def put(self, path, **kw):
        return self.request('PUT', path, **kw)


@pytest.fixture
def env(tmp_path, monkeypatch):
    """Fake bin folder (executable copies), interop marker, mode file; returns a helper object."""
    bin_dir = tmp_path / 'bin'
    bin_dir.mkdir()
    for src, name in (('fake_remote_control.py', 'remote-control.exe'), ('fake_powershell.py', 'powershell.exe')):
        dst = bin_dir / name
        shutil.copy(os.path.join(FAKE_BIN, src), dst)
        dst.chmod(dst.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    marker = tmp_path / 'WSLInterop'
    marker.write_text('enabled')
    monkeypatch.setattr(rcwin, 'INTEROP_PATHS', [str(marker)])
    monkeypatch.setenv('FAKE_RC_DIR', str(tmp_path))
    monkeypatch.setenv('PATH', f'{bin_dir}:/usr/bin:/bin')
    monkeypatch.setattr(backend, 'LOBBY_WAIT', 0)
    rcwin.clear_cache()

    class Env:
        dir = tmp_path
        exe = str(bin_dir / 'remote-control.exe')
        marker_path = marker

        def mode(self, **m):
            (tmp_path / 'mode.json').write_text(json.dumps(m))

        def calls(self):
            p = tmp_path / 'calls.jsonl'
            return [json.loads(x) for x in p.read_text().splitlines()] if p.exists() else []

        def ps_calls(self):
            p = tmp_path / 'ps_calls.jsonl'
            return [json.loads(x) for x in p.read_text().splitlines()] if p.exists() else []

    e = Env()
    e.mode()
    return e


def make_client(env, client=('127.0.0.1', 50000), **settings):
    values = {'exe_path': env.exe, 'install_dir': str(env.dir / 'install'), 'proxy': '', 'allow_non_local': False}
    values.update(settings)
    ctx = FakeCtx(env.dir / 'data', values)
    os.makedirs(ctx.data_dir, exist_ok=True)
    backend.setup(ctx)
    app = FastAPI()
    app.include_router(ctx.router, prefix='/api/ext/remote_control')
    return AsgiClient(app, client), ctx


def code_of(resp):
    return resp.json()['detail']['code'].rsplit('.', 1)[-1]


# ---------------------------------------------------------------- manifest

def test_manifest_valid():
    with open(os.path.join(PLUGIN_DIR, 'plugin.yaml'), encoding='utf-8') as f:
        m = yaml.safe_load(f)
    assert m['id'] == 'remote_control' == os.path.basename(PLUGIN_DIR)
    assert m['api'] == 1
    assert set(m['name']) == {'zh', 'en'} and set(m['description']) == {'zh', 'en'}
    assert m['license'] == 'Apache-2.0' and m['upstream'].startswith('https://')
    assert 'python' not in m
    keys = {s['key']: s for s in m['settings']}
    assert set(keys) == {'exe_path', 'install_dir', 'proxy', 'allow_non_local'}
    assert keys['allow_non_local']['default'] is False


# ---------------------------------------------------------------- parsers

def test_strip_noise_and_version():
    raw = ('\x1b[2m2026-11-26T20:34:15.164931Z\x1b[0m \x1b[31mERROR\x1b[0m \x1b[2miroh::socket\x1b[0m: dropped\n'
           'remote-control 0.3.10\n')
    assert rcwin.strip_noise(raw) == 'remote-control 0.3.10'
    assert rcwin.parse_version(raw) == '0.3.10'
    assert rcwin.newer('0.3.10', '0.3.9') and not rcwin.newer('0.3.5', '0.3.5') and not rcwin.newer('x', '0.1')


def test_parse_service_status():
    assert rcwin.parse_service_status('service: Running\ncommand: x') == {
        'installed': True, 'running': True, 'state': 'Running'}
    assert rcwin.parse_service_status('service: Stopped')['running'] is False
    assert rcwin.parse_service_status('service: not installed\nleftover helpers: []')['installed'] is False
    assert rcwin.parse_service_status('garbage')['installed'] is False


def test_parse_peek():
    text = '\n'.join([
        f'ok\tme\t{ME}\t1',
        'settings\tLEONHART\tMy PC\t1\t0\t1\t0\t1\tzh\t0',
        'relay\thttps://r.example:7843/\thome\t',
        f'dev\t{PHONE}\t1\t1\t-\tonline\t69.2\t2\t0\tHUAWEI ICL-AL20\tin',
        f'code\t0123456789abcdef\t100\trc1ABC',
    ])
    snap = rcwin.parse_peek(text, now=10_000)
    node = snap['node']
    assert node['id'] == ME and node['service'] is True
    assert node['name'] == 'LEONHART' and node['custom_name'] == 'My PC'
    assert node['settings'] == {'public': True, 'lan': False, 'boot': True, 'lock': False, 'awake': True,
                                'language': 'zh', 'host_only': False}
    assert node['relays'] == [{'url': 'https://r.example:7843/', 'state': 'home'}]
    assert node['codes'] == [{'token': '0123456789abcdef', 'code': 'rc1ABC', 'expires_at': 10_000 - 100 + 3600,
                              'used': False}]
    assert snap['devices'] == [{'id': PHONE, 'name': 'HUAWEI ICL-AL20', 'status': 'online', 'rtt_ms': 69.2,
                                'my_computer': True, 'listed': True, 'asking': 'in'}]
    assert rcwin.parse_peek('err\tnot running') is None
    assert rcwin.parse_peek('') is None


def test_parse_devices_and_code():
    devs = rcwin.parse_devices(f'HUAWEI ICL-AL20  offline      {PHONE}\nno devices\n')
    assert devs == [{'id': PHONE, 'name': 'HUAWEI ICL-AL20', 'status': 'offline', 'rtt_ms': None,
                     'my_computer': None, 'listed': None, 'asking': None}]
    assert rcwin.parse_code('ok\trc1Fj4V19abc\n') == 'rc1Fj4V19abc'
    assert rcwin.parse_code('rc1Fj4V19abc') == 'rc1Fj4V19abc'
    assert rcwin.parse_code('err\tnope') is None
    assert rcwin.parse_id(f'noise\n{ME}\n') == ME


def test_paths_and_quoting():
    assert rcwin.win_to_wsl_fallback('D:\\AI\\remote-control.exe') == '/mnt/d/AI/remote-control.exe'
    assert rcwin.win_to_wsl_fallback('C:\\') == '/mnt/c'
    assert rcwin.wsl_to_win_fallback('/mnt/d/AI/x.exe') == 'D:\\AI\\x.exe'
    assert rcwin.wsl_to_win_fallback('/home/x') is None
    assert rcwin.ps_quote("C:\\it's here") == "'C:\\it''s here'"


def test_same_origin_and_config_pairs():
    assert backend.same_origin(None, 'localhost:8000')
    assert backend.same_origin('http://localhost:8000', 'localhost:8000')
    assert not backend.same_origin('https://evil.example', 'localhost:8000')
    assert not backend.same_origin('null', 'localhost:8000')
    assert backend.config_pairs({'name': '  Lab PC ', 'lan': False, 'public': True}) == [
        'name', 'Lab PC', 'public', 'on', 'lan', 'off']
    assert backend.config_pairs({'name': ''}) == ['name', '']
    for bad in ({}, {'colour': 1}, {'lan': 'yes'}, {'name': 'x' * 41}, {'name': 'a\tb'}, {'name': 3}, None):
        with pytest.raises(ValueError):
            backend.config_pairs(bad)


def test_manifest_validation():
    ok = rcwin.validate_manifest(dict(SIGNED, urls=['http://x', SIGNED['urls'][0]], sha256='0' * 64, version='v0.3.1'))
    assert ok == {'version': '0.3.1', 'sha256': '0' * 64, 'urls': [SIGNED['urls'][0]]}
    for bad in ({'version': 'x', 'sha256': 'a' * 64, 'urls': ['https://y']},
                {'version': '1.0', 'sha256': 'zz', 'urls': ['https://y']},
                {'version': '1.0', 'sha256': 'a' * 64, 'urls': ['http://y']}, []):
        with pytest.raises(ValueError):
            rcwin.validate_manifest(bad)
    with pytest.raises(ValueError):
        rcwin.http_get('http://example.com/x')


# ---------------------------------------------------------------- routes

def test_status_with_node(env):
    client, _ = make_client(env)
    s = client.get('/api/ext/remote_control/status').json()
    assert s['host'] == {'ok': True, 'reason': None}
    assert s['exe']['source'] == 'setting' and s['exe']['version'] == '0.3.5'
    assert s['service'] == {'installed': True, 'running': True, 'state': 'Running'}
    assert s['node']['id'] == ME and s['id'] == ME
    assert [d['name'] for d in s['devices']] == ['HUAWEI ICL-AL20', 'PETER']
    assert s['devices'][0]['asking'] == 'in'
    assert s['latest'] is None and s['jobs_active'] == []


def test_status_without_node_falls_back_to_devices(env):
    env.mode(node=False, service='not installed')
    client, _ = make_client(env)
    s = client.get('/api/ext/remote_control/status?refresh=1').json()
    assert s['node'] is None
    assert s['service']['installed'] is False
    assert [(d['name'], d['status']) for d in s['devices']] == [('HUAWEI ICL-AL20', 'offline'), ('PETER', 'online')]
    assert s['id'] == ME


def test_status_exe_missing_and_host_unsupported(env, monkeypatch):
    client, _ = make_client(env, exe_path='')
    os.remove(env.exe)
    s = client.get('/api/ext/remote_control/status?refresh=1').json()
    assert s['exe']['path'] is None and s['node'] is None
    assert s['install_dir'] == str(env.dir / 'install')
    client2, _ = make_client(env, exe_path='/no/such/remote-control.exe')
    s2 = client2.get('/api/ext/remote_control/status?refresh=1').json()
    assert s2['exe']['setting_invalid'] is True and s2['exe']['path'] is None
    env.marker_path.unlink()
    monkeypatch.setattr(rcwin, 'PROC_VERSION', str(env.dir / 'no-proc-version'))
    s3 = client.get('/api/ext/remote_control/status?refresh=1').json()
    assert s3['host'] == {'ok': False, 'reason': 'not_wsl'}
    r = client.post('/api/ext/remote_control/launch')
    assert r.status_code == 409 and code_of(r) == 'host_unsupported'


def test_interop_off(env, monkeypatch):
    env.marker_path.unlink()
    pv = env.dir / 'version'
    pv.write_text('Linux version 5.15.167.4-microsoft-standard-WSL2')
    monkeypatch.setattr(rcwin, 'PROC_VERSION', str(pv))
    assert rcwin.interop_state() == 'interop_off'


def test_guard(env):
    client, _ = make_client(env, client=('192.168.1.20', 50000))
    r = client.post('/api/ext/remote_control/launch')
    assert r.status_code == 403 and code_of(r) == 'not_local'
    allowed, _ = make_client(env, client=('192.168.1.20', 50000), allow_non_local=True)
    assert allowed.post('/api/ext/remote_control/launch').status_code == 200
    local, _ = make_client(env)
    r = local.post('/api/ext/remote_control/launch', headers={'Origin': 'https://evil.example'})
    assert r.status_code == 403 and code_of(r) == 'cross_origin'
    r = local.post('/api/ext/remote_control/launch', headers={'Origin': 'http://localhost:8000'})
    assert r.status_code == 200
    assert any('Start-Process' in c for c in env.ps_calls())
    # the status lists connection codes: guarded as well
    r = client.get('/api/ext/remote_control/status')
    assert r.status_code == 403 and code_of(r) == 'not_local'
    # DNS rebinding: a loopback client but a foreign Host (and a matching Origin)
    r = local.get('/api/ext/remote_control/status',
                  headers={'Host': 'rc.example:8000', 'Origin': 'http://rc.example:8000'})
    assert r.status_code == 403 and code_of(r) == 'not_local'
    for host in ('127.0.0.1:8000', '[::1]:8000', 'localhost'):
        assert local.get('/api/ext/remote_control/status', headers={'Host': host}).status_code == 200


def test_config(env):
    client, _ = make_client(env)
    r = client.put('/api/ext/remote_control/config', json={'name': 'Lab PC', 'awake': False})
    assert r.status_code == 200 and r.json()['node']['id'] == ME
    assert ['set', 'name', 'Lab PC', 'awake', 'off'] in env.calls()
    r = client.put('/api/ext/remote_control/config', json={'lan': 'on'})
    assert r.status_code == 400 and code_of(r) == 'bad_request'
    env.mode(set_fail=True)
    r = client.put('/api/ext/remote_control/config', json={'lan': True})
    assert r.status_code == 500 and code_of(r) == 'set_failed'
    assert '\x1b' not in r.json()['detail']['params']['detail']


def test_install_refused_when_found_and_job_when_missing(env):
    client, ctx = make_client(env)
    r = client.post('/api/ext/remote_control/install')
    assert r.status_code == 409 and code_of(r) == 'already_installed'
    os.remove(env.exe)
    client2, ctx2 = make_client(env, exe_path='')
    r = client2.post('/api/ext/remote_control/install')
    assert r.status_code == 200 and r.json()['kind'] == 'install'
    assert ctx2.jobs.records[0]['params']['install_dir_wsl'] == str(env.dir / 'install')
    r = client2.post('/api/ext/remote_control/install')
    assert r.status_code == 409 and code_of(r) == 'busy'


def test_service_and_update_jobs(env):
    client, ctx = make_client(env)
    r = client.post('/api/ext/remote_control/service', json={'action': 'reboot'})
    assert r.status_code == 400
    r = client.post('/api/ext/remote_control/service', json={'action': 'install'})
    assert r.status_code == 200
    p = ctx.jobs.records[0]['params']
    assert p['action'] == 'install' and p['powershell'].endswith('powershell.exe')
    assert code_of(client.post('/api/ext/remote_control/service', json={'action': 'uninstall'})) == 'busy'
    ctx.jobs.records[0]['state'] = 'succeeded'
    r = client.post('/api/ext/remote_control/update')
    assert r.status_code == 200 and ctx.jobs.records[1]['params']['exe_wsl'] == env.exe


def test_code_and_revoke(env):
    env.mode(code='rc1TESTCODE')
    client, _ = make_client(env)
    r = client.post('/api/ext/remote_control/code')
    assert r.status_code == 200
    body = r.json()
    assert body['code'] == 'rc1TESTCODE' and body['token'] == '0123456789abcdef' and body['expires_at'] > 0
    assert env.calls() == [['ctl', '--', 'code'], ['ctl', '--', 'peek']]
    assert code_of(client.post('/api/ext/remote_control/code/revoke', json={'token': 'xyz'})) == 'bad_request'
    r = client.post('/api/ext/remote_control/code/revoke', json={'token': '0123456789abcdef'})
    assert r.status_code == 200 and ['ctl', '--', 'revoke', '0123456789abcdef'] in env.calls()
    env.mode(node=False)
    r = client.post('/api/ext/remote_control/code')
    assert r.status_code == 409 and code_of(r) == 'node_offline'


def test_check_update(env, monkeypatch):
    client, ctx = make_client(env)
    monkeypatch.setattr(rcwin, 'fetch_manifest',
                        lambda proxy, timeout: {'version': '0.3.10', 'sha256': 'a' * 64, 'urls': ['https://x']})
    r = client.post('/api/ext/remote_control/check_update')
    assert r.status_code == 200 and r.json()['latest']['update_available'] is True
    assert json.load(open(os.path.join(ctx.data_dir, 'latest.json')))['version'] == '0.3.10'

    def fail(proxy, timeout):
        raise OSError('offline')
    monkeypatch.setattr(rcwin, 'fetch_manifest', fail)
    r = client.post('/api/ext/remote_control/check_update')
    assert r.status_code == 502 and code_of(r) == 'download_failed'


# ---------------------------------------------------------------- worker

@pytest.fixture
def worker():
    spec = importlib.util.spec_from_file_location('rc_worker_test', os.path.join(PLUGIN_DIR, 'worker.py'))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def run_job(worker, job_dir, kind, params):
    job_dir.mkdir(parents=True, exist_ok=True)
    (job_dir / 'input.json').write_text(json.dumps({'id': 'j', 'kind': kind, 'params': params}))
    code = worker.main(str(job_dir))
    out = job_dir / ('result.json' if code == 0 else 'error.json')
    return code, json.loads(out.read_text())


def fake_download(payload):
    def http_get(url, proxy='', timeout=20, max_bytes=0, sink=None, progress=None):
        if len(payload) > max_bytes:
            raise ValueError('too_large')
        import hashlib
        sink.write(payload)
        if progress:
            progress(len(payload), len(payload))
        return hashlib.sha256(payload).hexdigest(), len(payload)
    return http_get


def test_worker_install(env, worker, monkeypatch):
    import hashlib
    exe_bytes = open(os.path.join(FAKE_BIN, 'fake_remote_control.py'), 'rb').read()
    sha = hashlib.sha256(exe_bytes).hexdigest()
    monkeypatch.setattr(worker.rcwin, 'fetch_manifest',
                        lambda proxy, timeout: {'version': '0.3.5', 'sha256': sha, 'urls': ['https://a/x.exe']})
    monkeypatch.setattr(worker.rcwin, 'http_get', fake_download(exe_bytes))
    folder = env.dir / 'Programs' / 'remote-control'
    code, res = run_job(worker, env.dir / 'job1', 'install',
                        {'install_dir_wsl': str(folder), 'install_dir_win': 'C:\\P\\remote-control', 'proxy': ''})
    assert code == 0, res
    assert res['version'] == '0.3.5' and res['sha256'] == sha
    assert res['path_win'] == 'C:\\P\\remote-control\\remote-control.exe'
    assert (folder / 'remote-control.exe').read_bytes() == exe_bytes
    assert not (folder / 'remote-control.exe.part').exists()
    assert not (env.dir / 'job1' / 'remote-control.exe.download').exists()


def test_worker_install_checksum_and_size(env, worker, monkeypatch):
    monkeypatch.setattr(worker.rcwin, 'fetch_manifest',
                        lambda proxy, timeout: {'version': '0.3.5', 'sha256': 'a' * 64, 'urls': ['https://a/x.exe']})
    monkeypatch.setattr(worker.rcwin, 'http_get', fake_download(b'MZ not the real thing'))
    folder = env.dir / 'inst'
    code, err = run_job(worker, env.dir / 'job2', 'install',
                        {'install_dir_wsl': str(folder), 'install_dir_win': 'C:\\x', 'proxy': ''})
    assert code == 1 and err['code'] == 'plugin.remote_control.checksum_mismatch'
    assert not (folder / 'remote-control.exe').exists()
    monkeypatch.setattr(worker.rcwin, 'MAX_EXE_BYTES', 4)
    code, err = run_job(worker, env.dir / 'job3', 'install',
                        {'install_dir_wsl': str(folder), 'install_dir_win': 'C:\\x', 'proxy': ''})
    assert code == 1 and err['code'] == 'plugin.remote_control.too_large'

    def offline(proxy, timeout):
        raise OSError('no network')
    monkeypatch.setattr(worker.rcwin, 'fetch_manifest', offline)
    code, err = run_job(worker, env.dir / 'job4', 'install',
                        {'install_dir_wsl': str(folder), 'install_dir_win': 'C:\\x', 'proxy': ''})
    assert code == 1 and err['code'] == 'plugin.remote_control.download_failed'


@pytest.mark.parametrize('ps_exit,expected', [(0, None), (1223, 'uac_declined'), (5, 'service_failed')])
def test_worker_service(env, worker, ps_exit, expected):
    env.mode(ps_exit=ps_exit)
    ps = shutil.which('powershell.exe')
    code, out = run_job(worker, env.dir / f'svc{ps_exit}', 'service',
                        {'action': 'install', 'exe_win': "D:\\it's\\remote-control.exe", 'powershell': ps})
    script = env.ps_calls()[-1]
    assert "-FilePath 'D:\\it''s\\remote-control.exe'" in script and '-Verb RunAs' in script
    assert 'install-service --from-lobby' in script
    if expected is None:
        assert code == 0 and out == {'action': 'install', 'exit_code': 0}
    else:
        assert code == 1 and out['code'] == f'plugin.remote_control.{expected}'
        if expected == 'service_failed':
            assert out['params']['exit_code'] == 5


def test_worker_update(env, worker):
    code, res = run_job(worker, env.dir / 'upd', 'update', {'exe_wsl': env.exe, 'exe_win': 'D:\\x.exe'})
    assert code == 0 and res['before'] == '0.3.5' and res['after'] == '0.3.5'
    assert 'updated to 0.3.6' in res['output']
    assert ['update', '-y'] in env.calls()


# ---------------------------------------------------------------- review round 1 guards

SIGNED = {'version': '0.3.1', 'sha256': '0' * 64, 'notes': 'test',
          'urls': ['https://github.com/Peteroooooooo/remote-control/releases/download/v0.3.1/remote-control.exe'],
          'sig': 'fc107aa84f23e17d30fa3bdf4088801a508d40269e7465e2eb3ce6aa70f24c5319a42156cd07255f733fe97c20832466d13a9c8feb9381510362f2076f27ae0c'}


def test_manifest_signature():
    # the test vector of upstream's update.rs
    assert rcwin.validate_manifest(SIGNED)['version'] == '0.3.1'
    for change in ({'version': '0.3.2'}, {'sha256': '1' * 64}, {'sig': '00' * 64}, {'sig': ''}, {'sig': 'zz'}):
        with pytest.raises(ValueError):
            rcwin.validate_manifest(dict(SIGNED, **change))
    with pytest.raises(ValueError):
        rcwin.validate_manifest(dict(SIGNED, urls=7))


def test_ps_quote_unicode_quotes():
    for q in "'\u2018\u2019\u201a\u201b":
        assert rcwin.ps_quote(f'C:\\O{q}Neill') == f"'C:\\O{q}{q}Neill'"


def test_lobby_detection():
    assert rcwin.lobby_in(['"D:\\AI\\remote-control.exe" lobby --hidden'])
    assert rcwin.lobby_in(['"D:\\AI\\remote-control.exe"', ''])
    assert rcwin.lobby_in(['D:\\AI\\remote-control.exe'])
    assert not rcwin.lobby_in(['', '"D:\\x.exe" service --key k', 'D:\\AI\\remote-control.exe  shell abc',
                               '"D:\\AI\\remote-control.exe" view abc --proof-stdin'])


def test_parse_saved_devices():
    text = (f'this device: LEONHART ({ME})\n'
            f'{PHONE}  HUAWEI ICL-AL20  my computer  192.168.1.5:5000\n'
            f'{"c" * 64}  PETER PC         trusted  \n')
    devs = rcwin.parse_devices(text)
    assert [(d['name'], d['my_computer'], d['status']) for d in devs] == [
        ('HUAWEI ICL-AL20', True, 'offline'), ('PETER PC', False, 'offline')]


def test_saved_device_with_unicode_line_separator():
    name = 'Lab\u2028workstation'
    rows = f'{PC}  {name}  my computer  192.168.1.5:5000\r\n{PHONE}  Phone  trusted\r\n'
    devices = rcwin.parse_devices(rows)
    assert [(d['id'], d['name'], d['my_computer']) for d in devices] == [(PC, name, True), (PHONE, 'Phone', False)]


def test_no_exe_calls_while_updating(env):
    client, ctx = make_client(env)
    assert client.get('/api/ext/remote_control/status').status_code == 200
    ctx.jobs.records.append({'id': 'u', 'kind': 'update', 'state': 'running', 'params': {}})
    before = len(env.calls())
    s = client.get('/api/ext/remote_control/status?refresh=1').json()
    assert len(env.calls()) == before and s['jobs_active'] == ['update'] and s['node']['id'] == ME
    for method, path, body in (('POST', '/code', None), ('POST', '/launch', None), ('PUT', '/config', {'lan': True}),
                               ('POST', '/update', None), ('POST', '/service', {'action': 'install'})):
        r = client.request(method, '/api/ext/remote_control' + path, json=body)
        assert r.status_code == 409 and code_of(r) == 'busy', path
    assert len(env.calls()) == before


def test_code_opens_the_lobby_first(env):
    env.mode(code='rc1TESTCODE')
    client, _ = make_client(env)
    assert client.post('/api/ext/remote_control/code').status_code == 200
    assert any('Start-Process' in c and '-Verb' not in c for c in env.ps_calls())


def test_service_refused_while_lobby_runs(env):
    env.mode(lobby_cmd='"D:\\AI\\remote-control.exe" lobby --hidden')
    client, ctx = make_client(env)
    r = client.post('/api/ext/remote_control/service', json={'action': 'install'})
    assert r.status_code == 409 and code_of(r) == 'lobby_running' and not ctx.jobs.records


def test_worker_install_never_overwrites(env, worker, monkeypatch):
    import hashlib
    payload = b'MZ fake exe'
    monkeypatch.setattr(worker.rcwin, 'fetch_manifest', lambda proxy, timeout: {
        'version': '0.3.5', 'sha256': hashlib.sha256(payload).hexdigest(), 'urls': ['https://a/x.exe']})
    monkeypatch.setattr(worker.rcwin, 'http_get', fake_download(payload))
    folder = env.dir / 'inst2'
    folder.mkdir()
    victim = env.dir / 'victim.txt'
    victim.write_text('keep me')
    (folder / 'remote-control.exe.part').symlink_to(victim)
    (folder / 'remote-control.exe').write_text('placed meanwhile')
    code, err = run_job(worker, env.dir / 'job5', 'install',
                        {'install_dir_wsl': str(folder), 'install_dir_win': 'C:\\x', 'proxy': ''})
    assert code == 1 and err['code'] == 'plugin.remote_control.already_installed'
    assert victim.read_text() == 'keep me'
    assert (folder / 'remote-control.exe').read_text() == 'placed meanwhile'
    assert not (folder / 'remote-control.exe.part').exists()


# ---------------------------------------------------------------- review round 2 guards

def test_exe_setting_must_name_remote_control(env, tmp_path):
    other = tmp_path / 'calc.exe'
    shutil.copy(env.exe, other)
    client, _ = make_client(env, exe_path=str(other))
    s = client.get('/api/ext/remote_control/status?refresh=1').json()
    assert s['exe']['setting_invalid'] is True and s['exe']['source'] != 'setting'


def test_status_busy_without_cache_while_updating(env):
    client, ctx = make_client(env)
    ctx.jobs.records.append({'id': 'u', 'kind': 'update', 'state': 'running', 'params': {}})
    r = client.get('/api/ext/remote_control/status')
    assert r.status_code == 409 and code_of(r) == 'busy' and env.calls() == []


def test_update_and_service_exclude_each_other(env):
    client, ctx = make_client(env)
    assert client.post('/api/ext/remote_control/update').status_code == 200
    ctx.jobs.records[0]['state'] = 'queued'
    r = client.post('/api/ext/remote_control/service', json={'action': 'install'})
    assert r.status_code == 409 and code_of(r) == 'busy'


def test_saved_device_role_from_the_end():
    line = f'{PHONE}  Office trusted backup  my computer  192.168.1.5:5000 [fe80::1]:6000'
    d = rcwin.parse_devices(line)[0]
    assert d['name'] == 'Office trusted backup' and d['my_computer'] is True


def test_uninstall_passes_the_user_key(env, worker):
    ps = shutil.which('powershell.exe')
    code, _ = run_job(worker, env.dir / 'unsvc', 'service',
                      {'action': 'uninstall', 'exe_win': r'D:\x\remote-control.exe', 'powershell': ps})
    assert code == 0 and 'uninstall-service --from-lobby' in env.ps_calls()[-1]


def test_install_fails_without_hard_links(env, worker, monkeypatch):
    import hashlib
    payload = b'MZ fake exe'
    monkeypatch.setattr(worker.rcwin, 'fetch_manifest', lambda proxy, timeout: {
        'version': '0.3.5', 'sha256': hashlib.sha256(payload).hexdigest(), 'urls': ['https://a/x.exe']})
    monkeypatch.setattr(worker.rcwin, 'http_get', fake_download(payload))

    def no_link(a, b):
        raise PermissionError('operation not permitted')
    monkeypatch.setattr(worker.os, 'link', no_link)
    folder = env.dir / 'inst3'
    code, err = run_job(worker, env.dir / 'job6', 'install',
                        {'install_dir_wsl': str(folder), 'install_dir_win': r'C:\x', 'proxy': ''})
    assert code == 1 and err['code'] == 'plugin.remote_control.download_failed'
    assert not (folder / 'remote-control.exe').exists() and not (folder / 'remote-control.exe.part').exists()


# ---------------------------------------------------------------- status polling and device routes

@pytest.mark.parametrize('node', [True, False])
def test_status_probe_intervals(env, monkeypatch, node):
    # Patch the backend's clocks only. asyncio needs its own real monotonic clock for subprocess timeouts.
    elapsed = 0.0
    epoch = 1_800_000_000.5
    monkeypatch.setattr(backend, 'time', SimpleNamespace(monotonic=lambda: elapsed, time=lambda: epoch + elapsed))
    lookup = AsyncMock(wraps=rcwin.find_exe)
    monkeypatch.setattr(rcwin, 'find_exe', lookup)
    client, _ = make_client(env)
    env.mode(node=node)

    def check_counts(slow, live):
        calls = env.calls()
        assert [calls.count([arg]) for arg in ('id', '--version', 'service-status')] == [slow] * 3
        assert lookup.await_count == slow
        assert calls.count(['ctl', '--', 'peek']) == live
        assert calls.count(['devices']) == (0 if node else live)

    def fetched(query=''):
        return client.get(API + '/status' + query).json()['fetched_at']

    assert fetched() == epoch and env.calls()[0] == ['id']
    elapsed = 2.0
    assert fetched() == epoch
    check_counts(1, 1)
    elapsed = 4.0
    assert fetched() == epoch + 4
    check_counts(1, 2)
    assert fetched('?refresh=1') == epoch + 4
    check_counts(2, 3)
    elapsed = 33.0
    assert fetched() == epoch + 33
    check_counts(2, 4)
    elapsed = 34.0
    assert fetched() == epoch + 34
    check_counts(3, 5)


@pytest.mark.parametrize('method,path,body', [
    ('POST', '/launch', None), ('POST', '/code', None), ('POST', '/code/revoke', {'token': '0' * 16}),
    ('PUT', '/config', {'lan': False}), ('POST', '/update', None), ('POST', '/service', {'action': 'install'}),
])
def test_changes_refresh_both_status_caches(env, method, path, body):
    client, ctx = make_client(env)
    first = client.get(API + '/status').json()
    env.mode(version='0.4.0', devices={})
    r = client.request(method, API + path, json=body)
    assert r.status_code == 200
    if ctx.jobs.records:
        job, = ctx.jobs.records
        job['state'] = 'running'
        during = client.get(API + '/status?refresh=1').json()
        assert during['fetched_at'] == first['fetched_at'] and during['devices'] == first['devices']
        job['state'] = 'succeeded'
    fresh = client.get(API + '/status').json()
    assert fresh['exe']['version'] == '0.4.0' and fresh['devices'] == []
    assert env.calls().count(['id']) == 2


@pytest.mark.parametrize('action', ['agree'])
def test_accept_incoming_device_request(env, action):
    client, ctx = make_client(env)
    before = client.get(API + '/status').json()
    assert not before['devices'][0]['listed'] and before['devices'][0]['asking'] == 'in'
    env.mode(version='0.4.0')
    offset = len(env.calls())
    r = client.post(f'{API}/devices/{PHONE}/{action}')
    assert r.status_code == 200
    fresh = r.json()
    assert fresh['devices'][0]['listed'] and fresh['devices'][0]['asking'] is None
    assert fresh['exe']['version'] == '0.4.0' and fresh == client.get(API + '/status').json()
    calls = env.calls()[offset:]
    assert [call for call in calls if call[0] == 'ctl'] == [
        ['ctl', '--', 'peek'], ['ctl', '--', action, PHONE], ['ctl', '--', 'peek']]
    assert ctx.log.lines == [('info', f'device {action} {PHONE[:10]}')]


def test_refuse_request_then_send_and_cancel_own_request(env):
    client, ctx = make_client(env)
    for route, command, asking in [('refuse', 'refuse', None), ('remember', 'remember', 'out'),
                                   ('cancel_remember', 'cancel-remember', None)]:
        offset = len(env.calls())
        r = client.post(f'{API}/devices/{PHONE}/{route}')
        assert r.status_code == 200
        device = r.json()['devices'][0]
        assert device['asking'] == asking and not device['listed']
        assert [a for a in env.calls()[offset:] if a[0] == 'ctl'] == [
            ['ctl', '--', 'peek'], ['ctl', '--', command, PHONE], ['ctl', '--', 'peek']]
        assert ctx.log.lines[-1] == ('info', f'device {command} {PHONE[:10]}')


def test_edit_and_remove_listed_device(env):
    client, ctx = make_client(env)
    path = f'{API}/devices/{PC}'
    name = '新' * 38 + '\u2028室'
    r = client.put(path, json={'my_computer': True, 'name': f' {name} '})
    assert r.status_code == 200
    device = r.json()['devices'][1]
    assert device['name'] == name and device['my_computer'] is True
    r = client.put(path, json={'name': ''})
    assert r.status_code == 200 and r.json()['devices'][1]['name'] == 'PETER'
    r = client.put(path, json={'my_computer': False})
    assert r.status_code == 200 and r.json()['devices'][1]['my_computer'] is False
    r = client.request('DELETE', path)
    assert r.status_code == 200 and [d['id'] for d in r.json()['devices']] == [PHONE]
    commands = [a for a in env.calls() if a[0] == 'ctl' and a[2] != 'peek']
    assert commands == [['ctl', '--', 'rename', PC, name], ['ctl', '--', 'auto', PC, '1'],
                        ['ctl', '--', 'rename', PC, ''], ['ctl', '--', 'auto', PC, '0'], ['ctl', '--', 'remove', PC]]
    assert ctx.log.lines == [('info', f'device {a[2]} {PC[:10]}') for a in commands]


def test_rename_device_with_leading_dash(env):
    client, _ = make_client(env)
    r = client.put(f'{API}/devices/{PC}', json={'name': '-Lab'})
    assert r.status_code == 200 and r.json()['devices'][1]['name'] == '-Lab'
    assert ['ctl', '--', 'rename', PC, '-Lab'] in env.calls()


@pytest.mark.parametrize('body', [None, [], 'text', {}, {'extra': True}, {'name': 5}, {'name': 'x' * 41},
                                  {'name': 'a\tb'}, {'name': '\ttrim'}, {'name': 'a\u0085'}, {'name': '\x00'},
                                  {'my_computer': 1}, {'my_computer': 'false'}, {'name': 'ok', 'my_computer': None}])
def test_device_put_bad_body(env, body):
    client, _ = make_client(env)
    r = client.put(f'{API}/devices/{PC}', json=body)
    assert r.status_code == 400 and code_of(r) == 'bad_request' and r.json()['detail']['params']['detail']
    assert env.calls() == []


@pytest.mark.parametrize('device_id,body', [('bad-id', {'name': 'Lab'}), (PC, {'name': 5})])
def test_invalid_device_put_precedes_busy_check(env, device_id, body):
    client, ctx = make_client(env)
    ctx.jobs.records.append({'kind': 'update', 'state': 'running'})
    r = client.put(f'{API}/devices/{device_id}', json=body)
    assert r.status_code == 400 and code_of(r) == 'bad_request'
    assert env.calls() == []


def test_stalled_device_put_allows_update_submission(env):
    client, _ = make_client(env)

    async def race():
        reading, resume = asyncio.Event(), asyncio.Event()

        async def stalled_upload(scope, receive, send):
            async def read_body():
                reading.set()
                await resume.wait()
                return await receive()
            await client.app(scope, read_body, send)

        slow = AsgiClient(stalled_upload, client.client)
        edit = asyncio.create_task(slow._call('PUT', f'{API}/devices/{PC}', {'name': 'Lab'}, None))
        try:
            await reading.wait()
            update = await client._call('POST', API + '/update', None, None)
        finally:
            resume.set()
            response = await edit
        return update, response

    update, edit = asyncio.run(asyncio.wait_for(race(), 10))
    assert update.status_code == 200 and update.json()['kind'] == 'update'
    assert edit.status_code == 409 and code_of(edit) == 'busy'
    assert env.calls() == []


@pytest.mark.parametrize('device_id', ['abc', 'A' * 64, '0' * 65])
def test_bad_device_id(env, device_id):
    client, _ = make_client(env)
    r = client.post(f'{API}/devices/{device_id}/agree')
    assert r.status_code == 400 and code_of(r) == 'bad_request' and r.json()['detail']['params']['detail']
    assert env.calls() == []


def test_device_must_still_be_in_live_snapshot(env):
    client, _ = make_client(env)
    assert client.get(API + '/status').json()['devices'][0]['id'] == PHONE
    offset = len(env.calls())
    env.mode(devices={})
    r = client.post(f'{API}/devices/{PHONE}/agree')
    assert r.status_code == 404 and code_of(r) == 'device_unknown'
    assert env.calls()[offset:] == [['ctl', '--', 'peek']]


@pytest.mark.parametrize('method,path,body,detail', [
    ('POST', f'{PC}/agree', None, 'no request'), ('POST', f'{PC}/refuse', None, 'no request'),
    ('POST', f'{PHONE}/cancel_remember', None, 'no request'), ('POST', f'{PC}/remember', None, 'device already listed'),
    ('PUT', PHONE, {'name': ''}, 'device is temporary'), ('DELETE', PHONE, None, 'device is temporary'),
])
def test_device_state_preconditions(env, method, path, body, detail):
    client, ctx = make_client(env)
    r = client.request(method, f'{API}/devices/{path}', json=body)
    assert r.status_code == 409 and code_of(r) == 'device_failed' and r.json()['detail']['params']['detail'] == detail
    assert env.calls() == [['ctl', '--', 'peek']] and ctx.log.lines == []


def test_failed_second_device_edit_exposes_first_change_on_next_poll(env):
    client, ctx = make_client(env)
    assert client.get(API + '/status').json()['devices'][1]['name'] == 'PETER'
    message = 'x' * 405 + 'device gone'
    env.mode(ctl_err={'auto': '\x1b[31m' + message + '\x1b[0m'}, version='0.4.0')
    r = client.put(f'{API}/devices/{PC}', json={'name': 'Lab', 'my_computer': True})
    assert r.status_code == 409 and code_of(r) == 'device_failed'
    assert r.json()['detail']['params']['detail'] == '…' + message[-399:]
    assert ctx.log.lines == [('info', f'device rename {PC[:10]}')]
    fresh = client.get(API + '/status').json()
    assert fresh['exe']['version'] == '0.4.0' and fresh['devices'][1]['name'] == 'Lab'
    assert fresh['devices'][1]['my_computer'] is False


@pytest.mark.parametrize('mode,commands', [
    ({'node': False}, [['ctl', '--', 'peek']]),
    ({'offline_on': 'agree'}, [['ctl', '--', 'peek'], ['ctl', '--', 'agree', PHONE]]),
])
def test_device_node_offline(env, mode, commands):
    env.mode(**mode)
    client, ctx = make_client(env)
    r = client.post(f'{API}/devices/{PHONE}/agree')
    assert r.status_code == 409 and code_of(r) == 'node_offline'
    assert env.calls() == commands and ctx.log.lines == []


def test_device_routes_guard_and_busy(env):
    local, ctx = make_client(env)
    external = AsgiClient(local.app, ('192.168.1.20', 50000))
    ctx.jobs.records.append({'kind': 'update', 'state': 'running'})
    posts = ('agree', 'refuse', 'remember', 'cancel_remember')
    routes = [('POST', f'{PHONE}/{op}', None) for op in posts]
    routes.extend([('PUT', PC, {'my_computer': False}), ('DELETE', PC, None)])
    for method, path, body in routes:
        for client, status, error in [(external, 403, 'not_local'), (local, 409, 'busy')]:
            r = client.request(method, f'{API}/devices/{path}', json=body)
            assert r.status_code == status and code_of(r) == error
    assert env.calls() == [] and env.ps_calls() == []


def test_device_ctl_reply():
    assert rcwin.ctl_error('ok\t\r\n') is None
    assert rcwin.ctl_error('ok\tboth\r\n') is None
    assert rcwin.ctl_error('err\t\x1b[31mrequest gone\x1b[0m\r\n') == 'request gone'
    assert rcwin.ctl_error('okay') is not None


def test_update_submission_waits_for_device_change(env, monkeypatch):
    client, ctx = make_client(env)
    run = rcwin.run
    find = rcwin.find_exe

    async def race():
        peeking = asyncio.Event()
        update_found_exe = asyncio.Event()

        async def pause_peek(argv, timeout):
            if argv[1:] == ['ctl', '--', 'peek'] and not peeking.is_set():
                peeking.set()
                await update_found_exe.wait()
            assert not ctx.jobs.records
            return await run(argv, timeout)

        async def find_exe(*args):
            found = await find(*args)
            if peeking.is_set():
                update_found_exe.set()
            return found

        monkeypatch.setattr(rcwin, 'run', pause_peek)
        monkeypatch.setattr(rcwin, 'find_exe', find_exe)
        change = asyncio.create_task(client._call('POST', f'{API}/devices/{PHONE}/agree', None, None))
        await peeking.wait()
        update = asyncio.create_task(client._call('POST', API + '/update', None, None))
        return await asyncio.gather(change, update)

    change, update = asyncio.run(asyncio.wait_for(race(), 10))
    assert change.status_code == update.status_code == 200
    assert change.json()['devices'][0]['listed'] and update.json()['kind'] == 'update'


# ---------------------------------------------------------------- UI polish review round 2 guards

def test_live_devices_fallback_role_unknown():
    d = rcwin.parse_devices(f'PETER            online       {"c" * 64}')[0]
    assert d['listed'] is None and d['my_computer'] is None


def test_exe_setting_change_drops_cached_exe(env, tmp_path):
    client, ctx = make_client(env)
    assert client.get('/api/ext/remote_control/status').json()['exe']['source'] == 'setting'
    other = tmp_path / 'other' / 'remote-control.exe'
    other.parent.mkdir()
    shutil.copy(env.exe, other)
    ctx.values['exe_path'] = str(other)
    s = client.get('/api/ext/remote_control/status').json()
    assert s['exe']['path'].endswith('other/remote-control.exe') or 'other' in s['exe']['path']


def test_remember_refused_while_the_other_side_asks(env):
    client, ctx = make_client(env)
    assert client.get(API + '/status').json()['devices'][0]['asking'] == 'in'
    offset = len(env.calls())
    r = client.post(f'{API}/devices/{PHONE}/remember')
    assert r.status_code == 409 and code_of(r) == 'device_failed'
    assert ['ctl', '--', 'remember', PHONE] not in env.calls()[offset:]


def test_upstream_038_unified_manifest_uses_signed_windows_asset():
    manifest = {'version': '0.3.8',
                'sha256': 'a38d2bad4c0f6a95c022949fd301971a8463fe04eb887ac5bbb9140f1ccf0130',
                'sig': '6bdfb0f48fd946a75a46b02e3b7c311329260407276472f73db537e1846fc877'
                       'c05fe84fceb6cddd9c55928f931fba4ebc019ba182e0ef2bf60c5f2e3137f607',
                'urls': ['https://github.com/Peteroooooooo/remote-control/releases/download/v0.3.8/remote-control.exe'],
                'android': {'code': 3008, 'sha256': 'd20289c8e8abe63e902f935ad6c79c1a7734ecdca4f3b7d333896b9c6007bdad',
                            'urls': ['https://github.com/Peteroooooooo/remote-control/releases/download/v0.3.8/remote-control.apk']}}
    assert rcwin.validate_manifest(manifest) == {k: manifest[k] for k in ('version', 'sha256', 'urls')}
    with pytest.raises(ValueError):
        rcwin.validate_manifest(dict(manifest, sha256=manifest['android']['sha256']))
