"""Remote Control plugin backend (plugin interface v1).

Installs and manages Peteroooooooo/remote-control (remote-control.exe) on the Windows host of this WSL console so
that a phone app or another Windows PC can control this computer. Routes under /api/ext/remote_control/:

  GET  status?refresh=1      host, exe, service, running node (settings, codes), devices, last update check
  POST check_update          read the upstream release manifest
  POST install               job: download, verify (SHA-256) and place remote-control.exe
  POST update                job: remote-control.exe update -y
  POST service {action}      job: install-service / uninstall-service through an elevated (UAC) start
  POST launch                open the Remote Control window on the Windows desktop
  POST code                  issue a connection code (ctl code)
  POST code/revoke {token}   revoke one (ctl revoke)
  PUT  config {...}          change settings (remote-control.exe set ...)
  POST devices/{id}/...      agree, refuse, remember or cancel_remember
  PUT / DELETE devices/{id}  change a listed device's name or role, or remove it

Every route (status too: it lists connection codes) is accepted only from a loopback client with a loopback Host
header (DNS rebinding) unless allow_non_local, and only without a foreign Origin header, because the console has
no login. Standard library + FastAPI only.
"""
import asyncio
import json
import os
import time
import unicodedata
from contextlib import asynccontextmanager

from fastapi import Body, Request

from . import rcwin

STATUS_TTL = 3.0
SLOW_TTL = 30.0
EXE_TIMEOUT = 8.0
LOOPBACK = {'127.0.0.1', '::1', '::ffff:127.0.0.1', 'localhost'}
LOOPBACK_HOSTS = {'127.0.0.1', 'localhost', '[::1]'}
QUIET_KINDS = ('update', 'service')   # while these run, remote-control.exe is not started for the status
LOBBY_WAIT = 2.5                      # seconds for a lobby started by `code` to come up before the code is issued
CONFIG_SWITCHES = ('public', 'lan', 'boot', 'lock', 'awake')
ACTIVE = ('queued', 'running')


def loopback_host(host):
    """True when a Host header names this computer by a loopback name (any port)."""
    host = (host or '').strip().lower()
    if host.startswith('['):
        name = host.split(']', 1)[0] + ']'
    else:
        name = host.rsplit(':', 1)[0] if host.count(':') == 1 else host
    return name in LOOPBACK_HOSTS


def same_origin(origin, host):
    """True when an Origin header names the same host[:port] as the Host header (or there is no Origin)."""
    if not origin:
        return True
    if origin == 'null':
        return False
    rest = origin.split('://', 1)[-1].split('/', 1)[0].lower()
    return bool(host) and rest == host.lower()


def config_pairs(body):
    """`set` arguments for a PUT config body; raises ValueError with a short reason."""
    if not isinstance(body, dict) or not body:
        raise ValueError('nothing to change')
    unknown = sorted(set(body) - {'name', *CONFIG_SWITCHES})
    if unknown:
        raise ValueError(f'unknown setting {unknown[0]}')
    pairs = []
    if 'name' in body:
        name = body['name']
        if not isinstance(name, str):
            raise ValueError('name must be text')
        name = name.strip()
        if len(name) > 40 or any(ord(c) < 32 or ord(c) == 127 for c in name):
            raise ValueError('name must be at most 40 characters without control characters')
        pairs += ['name', name]
    for key in CONFIG_SWITCHES:
        if key in body:
            if not isinstance(body[key], bool):
                raise ValueError(f'{key} must be true or false')
            pairs += [key, 'on' if body[key] else 'off']
    return pairs


def device_edits(body):
    """Validate the entire PUT before sending either control request."""
    if not isinstance(body, dict) or not body or body.keys() - {'name', 'my_computer'}:
        raise ValueError('expected name or my_computer')
    commands = []
    if 'name' in body:
        name = body['name']
        if not isinstance(name, str):
            raise ValueError('name must be text')
        if len(name.strip()) > 40 or any(unicodedata.category(c) in ('Cc', 'Cs') for c in name):
            raise ValueError('name must be at most 40 characters without control characters')
        commands.append(('rename', name.strip()))
    if 'my_computer' in body:
        if not isinstance(body['my_computer'], bool):
            raise ValueError('my_computer must be true or false')
        commands.append(('auto', '1' if body['my_computer'] else '0'))
    return commands


def setup(ctx):
    state = {'status': None, 'slow_until': float('-inf'), 'live_until': float('-inf'), 'latest': None}
    lock = asyncio.Lock()
    latest_file = os.path.join(ctx.data_dir, 'latest.json')
    try:
        with open(latest_file, encoding='utf-8') as f:
            state['latest'] = json.load(f)
    except (OSError, ValueError):
        pass

    # ---------------------------------------------------------- helpers

    def guard(request: Request):
        settings = ctx.settings()
        client = request.client.host if request.client else ''
        if not settings.get('allow_non_local') and (
                client not in LOOPBACK or not loopback_host(request.headers.get('host'))):
            raise ctx.error(403, 'not_local')
        if not same_origin(request.headers.get('origin'), request.headers.get('host')):
            raise ctx.error(403, 'cross_origin')

    def need_host():
        if rcwin.interop_state():
            raise ctx.error(409, 'host_unsupported')

    def active_kinds():
        return sorted({j.get('kind') for j in ctx.jobs.list() if j.get('state') in ACTIVE})

    def need_quiet():
        """Starting remote-control.exe while it updates itself (or while the service is being changed) can
        delete the staged new exe; changing routes wait for those jobs."""
        if any(k in QUIET_KINDS for k in active_kinds()):
            raise ctx.error(409, 'busy')

    async def install_dir():
        configured = (ctx.settings().get('install_dir') or '').strip()
        return configured or await rcwin.default_install_dir()

    async def exe():
        found = await rcwin.find_exe(ctx.settings().get('exe_path') or '', await install_dir())
        return found

    async def need_exe():
        need_host()
        found = await exe()
        if not found['wsl']:
            raise ctx.error(409, 'exe_missing')
        return found

    @asynccontextmanager
    async def changing_exe():
        # Job submission uses this lock too, including between a device check and its last ctl call.
        async with lock:
            need_quiet()
            yield await need_exe()

    async def call(found, *args, timeout=EXE_TIMEOUT):
        try:
            return await rcwin.run([found['wsl'], *args], timeout)
        except TimeoutError:
            raise ctx.error(504, 'timeout') from None
        except OSError as e:
            raise ctx.error(500, 'exe_failed', detail=str(e)[:400]) from None

    async def quiet(found, *args):
        """(code, stdout, stderr) or None when the call could not run."""
        try:
            return await rcwin.run([found['wsl'], *args], EXE_TIMEOUT)
        except (TimeoutError, OSError):
            return None

    def latest_view():
        latest = state['latest']
        if not latest:
            return None
        current = (state['status'] or {}).get('exe', {}).get('version')
        return {'version': latest['version'], 'checked_at': latest['checked_at'],
                'update_available': bool(current) and rcwin.newer(latest['version'], current)}

    async def live_facts(found):
        node, devices = None, []
        if found:
            peek = await quiet(found, 'ctl', '--', 'peek')
            snap = rcwin.parse_peek(peek[1]) if peek and peek[0] == 0 else None
            if snap:
                node, devices = snap['node'], snap['devices']
            else:
                fallback = await quiet(found, 'devices')
                if fallback and fallback[0] == 0:
                    devices = rcwin.parse_devices(fallback[1])
        return {'node': node, 'devices': devices, 'fetched_at': time.time()}

    async def read_id(found):
        ident = await quiet(found, 'id')
        return rcwin.parse_id(ident[1]) if ident and ident[0] == 0 else None

    async def all_facts():
        reason = rcwin.interop_state()
        slow = {
            'host': {'ok': reason is None, 'reason': reason},
            'exe': {'path': None, 'source': None, 'version': None, 'setting_invalid': False},
            'install_dir': None, 'service': None, 'id': None,
        }
        if reason:
            return None, slow, await live_facts(None)
        slow['install_dir'] = await install_dir()
        found = await rcwin.find_exe(ctx.settings().get('exe_path') or '', slow['install_dir'])
        slow['exe'].update(path=found['win'], source=found['source'], setting_invalid=found['setting_invalid'])
        if not found['wsl']:
            return None, slow, await live_facts(None)
        # `id` first: on a computer without a device key yet, each of these calls would create one
        slow['id'] = await read_id(found)
        version, service, live = await asyncio.gather(
            quiet(found, '--version'), quiet(found, 'service-status'), live_facts(found))
        if version and version[0] == 0:
            slow['exe']['version'] = rcwin.parse_version(version[1])
        slow['service'] = rcwin.parse_service_status(service[1] if service and service[0] == 0 else '')
        return found, slow, live

    def invalidate():
        # Retain the last response so it can still be served while the updater owns the exe.
        state['slow_until'] = state['live_until'] = float('-inf')
        rcwin.clear_cache()

    def exe_settings():
        s = ctx.settings()
        return (s.get('exe_path') or '', s.get('install_dir') or '')

    async def status_locked(refresh=False):
        now = time.monotonic()
        # the shown exe must be the one the changing routes use: a settings change drops the slow facts
        if state.get('exe_settings') != exe_settings():
            state['slow_until'] = float('-inf')
            state['exe_settings'] = exe_settings()
        if any(k in QUIET_KINDS for k in active_kinds()):
            if state['status'] is None:
                raise ctx.error(409, 'busy')
        elif refresh or now >= min(state['live_until'], state['slow_until']):
            if refresh:
                invalidate()
            if now >= state['slow_until']:
                state['found'], state['slow'], live = await all_facts()
                state['slow_until'] = time.monotonic() + SLOW_TTL
            else:
                if state['found'] and not state['slow']['id']:
                    state['slow']['id'] = await read_id(state['found'])
                live = await live_facts(state['found'])
            state['live_until'] = time.monotonic() + STATUS_TTL
            if not state['slow']['id'] and live['node']:
                state['slow']['id'] = live['node']['id']
            state['status'] = {**state['slow'], **live}
        return {**state['status'], 'latest': latest_view(), 'jobs_active': active_kinds()}

    async def submit(kind, params, title, target=''):
        """Queues a job. Holds the status lock, so no status probe of the exe is running when an update or a
        service change starts (a probe can delete the updater's staged exe)."""
        busy = {'install': ('install', 'update'), 'update': ('install', 'update', 'service'),
                'service': ('service', 'update')}[kind]
        async with lock:
            if any(k in busy for k in active_kinds()):
                raise ctx.error(409, 'busy')
            invalidate()
            return ctx.jobs.submit(kind, params, title=title, target=target)

    # ---------------------------------------------------------- routes

    @ctx.router.get('/status')
    async def get_status(request: Request, refresh: int = 0):
        guard(request)
        async with lock:
            return await status_locked(bool(refresh))

    @ctx.router.post('/check_update')
    async def check_update(request: Request):
        guard(request)
        need_host()
        try:
            manifest = await asyncio.to_thread(rcwin.fetch_manifest, ctx.settings().get('proxy') or '', 20)
        except OSError as e:
            raise ctx.error(502, 'download_failed', detail=str(e)[:400]) from None
        state['latest'] = {'version': manifest['version'], 'checked_at': int(time.time())}
        try:
            tmp = latest_file + '.tmp'
            with open(tmp, 'w', encoding='utf-8') as f:
                json.dump(state['latest'], f)
            os.replace(tmp, latest_file)
        except OSError as e:
            ctx.log.warn(f'cannot save the update check: {e}')
        if not state['status']:
            async with lock:
                await status_locked()
        return {'latest': latest_view()}

    @ctx.router.post('/install')
    async def install(request: Request):
        guard(request)
        need_host()
        found = await exe()
        if found['wsl']:
            raise ctx.error(409, 'already_installed', path=found['win'] or found['wsl'])
        folder = await install_dir()
        folder_wsl = rcwin.to_wsl(folder) if folder else None
        if not folder or not folder_wsl:
            raise ctx.error(400, 'bad_request', detail='no install folder (set one in the plugin settings)')
        ctx.log.info(f'installing remote-control.exe into {folder}')
        return await submit('install', {'install_dir_win': folder, 'install_dir_wsl': folder_wsl,
                                  'proxy': ctx.settings().get('proxy') or ''}, 'install', folder)

    @ctx.router.post('/update')
    async def update(request: Request):
        guard(request)
        need_quiet()
        found = await need_exe()
        ctx.log.info(f'updating {found["win"]}')
        return await submit('update', {'exe_wsl': found['wsl'], 'exe_win': found['win']}, 'update', found['win'] or '')

    @ctx.router.post('/service')
    async def service(request: Request, body: dict = Body(default=None)):
        guard(request)
        action = (body or {}).get('action')
        if action not in ('install', 'uninstall'):
            raise ctx.error(400, 'bad_request', detail='action must be install or uninstall')
        need_quiet()
        found = await need_exe()
        ps = rcwin.find_powershell()
        if not ps:
            raise ctx.error(500, 'exe_failed', detail='powershell.exe not found')
        # With a lobby running, the service would start while the lobby holds the device key; the lobby's own
        # Settings page does the handover. Unknown (None) is let through: the job reports what happens.
        if await rcwin.lobby_running():
            raise ctx.error(409, 'lobby_running')
        ctx.log.info(f'{action}-service via an elevated start of {found["win"]}')
        return await submit('service', {'action': action, 'exe_win': found['win'], 'powershell': ps},
                      f'service {action}', found['win'] or '')

    async def open_lobby(found):
        """Starts the lobby; a running one (also in the tray) shows its window instead of a second one."""
        try:
            code, out, err = await rcwin.powershell(f'Start-Process -FilePath {rcwin.ps_quote(found["win"])}', 15)
        except TimeoutError:
            raise ctx.error(504, 'timeout') from None
        except OSError as e:
            raise ctx.error(500, 'launch_failed', detail=str(e)[:400]) from None
        if code != 0:
            raise ctx.error(500, 'launch_failed', detail=rcwin.short(err or out))
        invalidate()

    @ctx.router.post('/launch')
    async def launch(request: Request):
        guard(request)
        async with changing_exe() as found:
            await open_lobby(found)
        return {'ok': True}

    @ctx.router.post('/code')
    async def code(request: Request):
        guard(request)
        async with changing_exe() as found:
            # The code lives only while the lobby is open, and the first connection is confirmed there.
            await open_lobby(found)
            await asyncio.sleep(LOBBY_WAIT)
            rc, out, err = await call(found, 'ctl', '--', 'code')
            text = rcwin.parse_code(out) if rc == 0 else None
            if not text:
                raise ctx.error(409, 'node_offline')
            token = expires = None
            peek = await quiet(found, 'ctl', '--', 'peek')
            snap = rcwin.parse_peek(peek[1]) if peek and peek[0] == 0 else None
            for c in (snap or {}).get('node', {}).get('codes', []):
                if c['code'] == text:
                    token, expires = c['token'], c['expires_at']
            if expires is None:
                expires = int(time.time()) + rcwin.CODE_LIFETIME_S
            invalidate()
        ctx.log.info('issued a connection code')
        return {'token': token, 'code': text, 'expires_at': expires}

    @ctx.router.post('/code/revoke')
    async def revoke(request: Request, body: dict = Body(default=None)):
        guard(request)
        token = (body or {}).get('token')
        if not isinstance(token, str) or not rcwin.TOKEN_RE.match(token):
            raise ctx.error(400, 'bad_request', detail='token must be 16 hex digits')
        async with changing_exe() as found:
            rc, out, err = await call(found, 'ctl', '--', 'revoke', token)
            if rc != 0 or not rcwin.strip_noise(out).startswith('ok'):
                if rc != 0 and not out.strip():
                    raise ctx.error(409, 'node_offline')
                raise ctx.error(500, 'exe_failed', detail=rcwin.short(err or out))
            invalidate()
        return {'ok': True}

    @ctx.router.put('/config')
    async def config(request: Request, body: dict = Body(default=None)):
        guard(request)
        try:
            pairs = config_pairs(body)
        except ValueError as e:
            raise ctx.error(400, 'bad_request', detail=str(e)) from None
        async with changing_exe() as found:
            rc, out, err = await call(found, 'set', *pairs, timeout=20)
            if rc != 0:
                raise ctx.error(500, 'set_failed', detail=rcwin.short(err or out))
            ctx.log.info(f'changed settings: {", ".join(pairs[0::2])}')
            return await status_locked(True)

    async def device_ctl(found, *args):
        rc, out, _ = await call(found, 'ctl', '--', *args)
        if rc != 0:
            raise ctx.error(409, 'node_offline')
        error = rcwin.ctl_error(out)
        if error is not None:
            raise ctx.error(409, 'device_failed', detail=error)
        return out

    async def change_device(request, id, action):
        guard(request)
        if not rcwin.ID_RE.fullmatch(id):
            raise ctx.error(400, 'bad_request', detail='id must be 64 lowercase hex digits')
        if action == 'edit':
            try:
                commands = device_edits(await request.json())
            except ValueError as e:
                raise ctx.error(400, 'bad_request', detail=str(e)) from None
        else:
            commands = [(action,)]

        async with changing_exe() as found:
            snap = rcwin.parse_peek(await device_ctl(found, 'peek'))
            if snap is None:
                raise ctx.error(409, 'device_failed', detail='invalid device snapshot')
            device = next((d for d in snap['devices'] if d['id'] == id), None)
            if device is None:
                raise ctx.error(404, 'device_unknown')
            if action in ('agree', 'refuse') and device['asking'] != 'in':
                raise ctx.error(409, 'device_failed', detail='no request')
            if action == 'cancel-remember' and device['asking'] != 'out':
                raise ctx.error(409, 'device_failed', detail='no request')
            if action == 'remember' and device['listed']:
                raise ctx.error(409, 'device_failed', detail='device already listed')
            # `remember` while the other side asks is upstream's "agree": only send it with no request either way
            if action == 'remember' and device['asking'] is not None:
                raise ctx.error(409, 'device_failed', detail='a request is pending')
            if action in ('edit', 'remove') and not device['listed']:
                raise ctx.error(409, 'device_failed', detail='device is temporary')

            # A rename may succeed even if the following auto request fails.
            invalidate()
            for command, *args in commands:
                await device_ctl(found, command, id, *args)
                ctx.log.info(f'device {command} {id[:10]}')
            return await status_locked()

    @ctx.router.post('/devices/{id}/agree')
    async def agree(request: Request, id: str):
        return await change_device(request, id, 'agree')

    @ctx.router.post('/devices/{id}/refuse')
    async def refuse(request: Request, id: str):
        return await change_device(request, id, 'refuse')

    @ctx.router.post('/devices/{id}/remember')
    async def remember(request: Request, id: str):
        return await change_device(request, id, 'remember')

    @ctx.router.post('/devices/{id}/cancel_remember')
    async def cancel_remember(request: Request, id: str):
        return await change_device(request, id, 'cancel-remember')

    @ctx.router.put('/devices/{id}')
    async def edit_device(request: Request, id: str):
        return await change_device(request, id, 'edit')

    @ctx.router.delete('/devices/{id}')
    async def remove_device(request: Request, id: str):
        return await change_device(request, id, 'remove')
