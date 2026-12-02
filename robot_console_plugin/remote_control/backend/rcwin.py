"""Windows-host helpers of the remote_control plugin: WSL interop, finding and running remote-control.exe,
parsing its output, and reading the upstream release manifest.

Standard library only. backend/__init__.py (console process) and worker.py (job process) both use it; worker.py
loads this file by path so that the FastAPI parts of the backend are never imported there.
"""
import asyncio
import hashlib
import json
import os
import re
import shutil
import signal
import subprocess
import time
import urllib.request

INTEROP_PATHS = ['/proc/sys/fs/binfmt_misc/WSLInterop', '/proc/sys/fs/binfmt_misc/WSLInterop-late']
PROC_VERSION = '/proc/version'
POWERSHELL_FALLBACK = '/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe'
EXE_NAME = 'remote-control.exe'

MANIFEST_URLS = ['https://github.com/Peteroooooooo/remote-control/releases/latest/download/latest.json']
API_LATEST = 'https://api.github.com/repos/Peteroooooooo/remote-control/releases/latest'
USER_AGENT = 'robot-console-remote-control-plugin'
MAX_EXE_BYTES = 200 * 1024 * 1024
CODE_LIFETIME_S = 3600            # remote-control's connection codes live one hour

ID_RE = re.compile(r'^[0-9a-f]{64}$')
TOKEN_RE = re.compile(r'^[0-9a-f]{16}$')
VERSION_RE = re.compile(r'^\d+(?:\.\d+){1,3}$')
SHA_RE = re.compile(r'^[0-9a-f]{64}$')
ANSI_RE = re.compile(r'\x1b\[[0-9;?]*[ -/]*[@-~]')
TRACE_RE = re.compile(r'^\s*\d{4}-\d\d-\d\dT[\d:.]+Z?\s+(TRACE|DEBUG|INFO|WARN|ERROR)\s+\S+')
DRIVE_RE = re.compile(r'^([A-Za-z]):[\\/]?(.*)$')
MNT_RE = re.compile(r'^/mnt/([a-z])(?:/(.*))?$')


# ---------------------------------------------------------------- host and paths

def interop_state():
    """None when Windows programs can be run from here; else 'not_wsl' or 'interop_off'."""
    if any(os.path.exists(p) for p in INTEROP_PATHS):
        return None
    try:
        with open(PROC_VERSION, encoding='utf-8', errors='replace') as f:
            version = f.read().lower()
    except OSError:
        version = ''
    return 'interop_off' if ('microsoft' in version or 'wsl' in version) else 'not_wsl'


def win_to_wsl_fallback(path):
    m = DRIVE_RE.match(path or '')
    if not m:
        return None
    rest = m.group(2).replace('\\', '/').strip('/')
    return f'/mnt/{m.group(1).lower()}' + (f'/{rest}' if rest else '')


def wsl_to_win_fallback(path):
    m = MNT_RE.match(path or '')
    if not m:
        return None
    rest = (m.group(2) or '').strip('/').replace('/', '\\')
    return f'{m.group(1).upper()}:\\{rest}'


def _wslpath(flag, path):
    if not shutil.which('wslpath'):
        return None
    try:
        out = subprocess.run(['wslpath', flag, path], capture_output=True, text=True, timeout=5,
                             stdin=subprocess.DEVNULL)
    except (OSError, subprocess.SubprocessError):
        return None
    value = out.stdout.strip()
    return value if out.returncode == 0 and value else None


def to_wsl(path):
    """A Windows or WSL path as a WSL path (None when it cannot be converted)."""
    path = (path or '').strip().strip('"')
    if not path:
        return None
    if path.startswith('/'):
        return path
    return _wslpath('-u', path) or win_to_wsl_fallback(path)


def to_windows(path):
    path = (path or '').strip()
    if not path:
        return None
    if DRIVE_RE.match(path) or path.startswith('\\\\'):
        return path
    return _wslpath('-w', path) or wsl_to_win_fallback(path)


def find_powershell():
    found = shutil.which('powershell.exe')
    if found:
        return found
    return POWERSHELL_FALLBACK if os.path.isfile(POWERSHELL_FALLBACK) else None


PS_QUOTES = "'\u2018\u2019\u201a\u201b"     # PowerShell takes each of these as a single quote


def ps_quote(text):
    """A PowerShell single-quoted string literal (every quote character PowerShell knows is doubled)."""
    return "'" + ''.join(c + c if c in PS_QUOTES else c for c in str(text)) + "'"


def ps_script(body):
    """PowerShell command text that prints UTF-8 (paths with non-ASCII characters survive)."""
    return '[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; ' + body


# ---------------------------------------------------------------- running programs

async def run(argv, timeout=10.0):
    """Run argv without a shell; returns (exit code, stdout, stderr). Raises TimeoutError (process killed)."""
    proc = await asyncio.create_subprocess_exec(
        *[str(a) for a in argv], stdin=asyncio.subprocess.DEVNULL,
        stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE, start_new_session=True)
    try:
        out, err = await asyncio.wait_for(proc.communicate(), timeout)
    except asyncio.TimeoutError:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except (ProcessLookupError, PermissionError):
            pass
        await proc.wait()
        raise TimeoutError(f'{os.path.basename(str(argv[0]))} took longer than {timeout:g} s') from None
    return proc.returncode, out.decode('utf-8', 'replace'), err.decode('utf-8', 'replace')


def run_sync(argv, timeout=10.0):
    """run() for the worker process (blocking)."""
    try:
        out = subprocess.run([str(a) for a in argv], capture_output=True, timeout=timeout,
                             stdin=subprocess.DEVNULL, start_new_session=True)
    except subprocess.TimeoutExpired:
        raise TimeoutError(f'{os.path.basename(str(argv[0]))} took longer than {timeout:g} s') from None
    return out.returncode, out.stdout.decode('utf-8', 'replace'), out.stderr.decode('utf-8', 'replace')


async def powershell(body, timeout=15.0):
    ps = find_powershell()
    if not ps:
        raise FileNotFoundError('powershell.exe not found')
    return await run([ps, '-NoProfile', '-NonInteractive', '-Command', ps_script(body)], timeout)


_cache = {}


def _cached(key, ttl):
    hit = _cache.get(key)
    return hit[1] if hit and time.monotonic() - hit[0] < ttl else KeyError


def _store(key, value):
    _cache[key] = (time.monotonic(), value)
    return value


def clear_cache():
    _cache.clear()


async def local_appdata():
    """%LOCALAPPDATA% of the Windows user (cached), or None."""
    hit = _cached('localappdata', 3600)
    if hit is not KeyError:
        return hit
    try:
        code, out, _ = await powershell('Write-Output $env:LOCALAPPDATA', 15)
    except (OSError, TimeoutError):
        return None
    value = out.strip().splitlines()[-1].strip() if code == 0 and out.strip() else None
    return _store('localappdata', value) if value else None


async def default_install_dir():
    base = await local_appdata()
    return base.rstrip('\\') + '\\Programs\\remote-control' if base else None


async def running_exe():
    """Path (Windows form) of a running remote-control.exe, cached for a while; None when none runs."""
    hit = _cached('process', 30)
    if hit is not KeyError:
        return hit
    try:
        code, out, _ = await powershell(
            '(Get-Process remote-control -ErrorAction SilentlyContinue | Where-Object { $_.Path } | '
            'Select-Object -First 1 -ExpandProperty Path)', 15)
    except (OSError, TimeoutError):
        return None
    lines = [ln.strip() for ln in strip_noise(out).splitlines() if ln.strip()]
    value = lines[-1] if code == 0 and lines and lines[-1].lower().endswith('.exe') else None
    _cache['process'] = (time.monotonic() - (0 if value else 15), value)   # retry a miss after 15 s
    return value


def _find_local(setting, install_dir_win):
    """The part of find_exe that touches the file system and wslpath (blocking: run it in a thread)."""
    out = {'wsl': None, 'win': None, 'source': None, 'setting_invalid': False}
    candidates = []
    if (setting or '').strip():
        wsl = to_wsl(setting)
        # only a file named remote-control.exe: the setting must not turn the status probe into "run anything"
        if wsl and os.path.basename(wsl.replace('\\', '/')).lower() == EXE_NAME and os.path.isfile(wsl):
            candidates.append((wsl, 'setting'))
        else:
            out['setting_invalid'] = True
    if install_dir_win:
        base = to_wsl(install_dir_win)
        if base:
            candidates.append((os.path.join(base, EXE_NAME), 'install_dir'))
    on_path = shutil.which(EXE_NAME)
    if on_path:
        candidates.append((on_path, 'path'))
    for wsl, source in candidates:
        if os.path.isfile(wsl):
            out.update(wsl=wsl, win=to_windows(wsl) or wsl, source=source)
            return out
    return out


def _local_file(win_path):
    wsl = to_wsl(win_path)
    return wsl if wsl and os.path.isfile(wsl) else None


async def find_exe(setting, install_dir_win):
    """Locate remote-control.exe. Returns {wsl, win, source, setting_invalid}; wsl/win/source None when absent.
    Path conversion and file checks run in a thread (wslpath or a stalled drvfs mount must not block the loop)."""
    out = await asyncio.to_thread(_find_local, setting, install_dir_win)
    if out['wsl']:
        return out
    proc = await running_exe()
    if proc:
        wsl = await asyncio.to_thread(_local_file, proc)
        if wsl:
            out.update(wsl=wsl, win=proc, source='process')
    return out


def lobby_in(command_lines):
    """True when one of the command lines (Win32_Process.CommandLine) is a Remote Control lobby: started without
    a command or with `lobby`. The service, its helpers, view, shell and the plugin's short calls have others;
    processes of other users or SYSTEM show an empty command line and are skipped."""
    for cmd in command_lines:
        cmd = cmd.strip()
        if not cmd:
            continue
        if cmd.startswith('"'):
            end = cmd.find('"', 1)
            rest = cmd[end + 1:] if end > 0 else ''
        else:
            rest = cmd.split(None, 1)[1] if len(cmd.split(None, 1)) > 1 else ''
        words = rest.split()
        if not words or words[0] == 'lobby':
            return True
    return False


async def lobby_running():
    """True when a Remote Control lobby (window or tray icon) runs for this Windows user; None when unknown."""
    try:
        code, out, _ = await powershell(
            "Get-CimInstance Win32_Process -Filter \"Name='remote-control.exe'\" | "
            'ForEach-Object { Write-Output ("cmd:" + $_.CommandLine) }', 20)
    except (OSError, TimeoutError):
        return None
    if code != 0:
        return None
    return lobby_in([ln[4:] for ln in strip_noise(out).splitlines() if ln.startswith('cmd:')])


# ---------------------------------------------------------------- output parsing

def strip_noise(text):
    """Text without ANSI colours and without tracing log lines (iroh writes some to stderr)."""
    lines = ANSI_RE.sub('', text or '').replace('\r\n', '\n').split('\n')
    return '\n'.join(ln for ln in lines if not TRACE_RE.match(ln)).strip()


def short(text, limit=400):
    text = strip_noise(text)
    return text if len(text) <= limit else '…' + text[-(limit - 1):]


def parse_version(text):
    m = re.search(r'remote-control\s+v?(\d+(?:\.\d+){1,3})', strip_noise(text))
    return m.group(1) if m else None


def version_key(v):
    try:
        return tuple(int(x) for x in str(v).split('.'))
    except ValueError:
        return ()


def newer(a, b):
    """True when version a is newer than version b."""
    ka, kb = version_key(a), version_key(b)
    return bool(ka) and bool(kb) and ka > kb


def parse_service_status(text):
    """{installed, running, state} from `service-status`."""
    for line in strip_noise(text).splitlines():
        if line.lower().startswith('service:'):
            state = line.split(':', 1)[1].strip()
            installed = state.lower().replace(' ', '') not in ('notinstalled', '')
            return {'installed': installed, 'running': state.lower() == 'running', 'state': state or None}
    return {'installed': False, 'running': False, 'state': None}


def _strip_ok(text):
    text = strip_noise(text)
    if text.startswith('ok\t'):
        return text[3:]
    if text == 'ok' or text.startswith('ok\n'):
        return text[2:].lstrip('\n')
    return None


def ctl_error(text):
    """None for an ok reply, otherwise the node's bounded error detail."""
    tag, _, detail = strip_noise(text).partition('\t')
    if tag == 'ok' or tag.startswith('ok\n'):
        return None
    return short(detail) if tag == 'err' else 'unexpected ctl reply'


def _bit(value):
    return value.strip() == '1'


def parse_peek(text, now=None):
    """The running node's snapshot (`ctl peek`), or None when the output is not a snapshot."""
    body = _strip_ok(text)
    if body is None:
        return None
    now = time.time() if now is None else now
    node = None
    settings = None
    relays, devices, codes = [], [], []
    # Snapshot records use LF (CRLF is normalized by strip_noise). U+2028 can occur inside a name.
    for line in body.split('\n'):
        f = line.split('\t')
        kind = f[0]
        if kind == 'me' and len(f) >= 2 and ID_RE.match(f[1]):
            node = {'id': f[1], 'service': len(f) > 2 and _bit(f[2])}
        elif kind == 'settings' and len(f) >= 10:
            settings = {
                'name': f[1], 'custom_name': f[2],
                'settings': {'public': _bit(f[3]), 'lan': _bit(f[4]), 'boot': _bit(f[5]), 'lock': _bit(f[6]),
                             'awake': _bit(f[7]), 'language': f[8], 'host_only': _bit(f[9])},
            }
        elif kind == 'relay' and len(f) >= 3:
            relays.append({'url': f[1], 'state': f[2]})
        elif kind == 'dev' and len(f) >= 10 and ID_RE.match(f[1]):
            try:
                rtt = float(f[6])
            except ValueError:
                rtt = None
            ask = f[10].strip() if len(f) > 10 else '-'
            devices.append({
                'id': f[1], 'name': f[9], 'status': f[5], 'rtt_ms': rtt,
                'my_computer': _bit(f[3]), 'listed': _bit(f[2]),
                'asking': ask if ask in ('in', 'out') else None,
            })
        elif kind == 'code' and len(f) >= 4 and TOKEN_RE.match(f[1]):
            if f[2].strip().isdigit():                      # code <token> <age s> <text>   (snapshot)
                text_, expires, used = f[3], int(now) - int(f[2]) + CODE_LIFETIME_S, False
            elif len(f) >= 5 and f[3].strip().isdigit():    # code <token> <text> <expires> <age> [by]
                text_, expires, used = f[2], int(f[3]), len(f) > 5 and bool(f[5].strip())
            else:
                continue
            if text_:
                codes.append({'token': f[1], 'code': text_, 'expires_at': expires, 'used': used})
    if not node:
        return None
    node.update(settings or {'name': '', 'custom_name': '',
                             'settings': {'public': False, 'lan': False, 'boot': False, 'lock': False,
                                          'awake': False, 'language': 'auto', 'host_only': False}})
    node['relays'] = relays
    node['codes'] = codes
    return {'node': node, 'devices': devices}


DEVICE_LINE_RE = re.compile(r'^(?P<name>.+?)\s+(?P<status>\S+)\s+(?P<id>[0-9a-f]{64})\s*$')


# id, name (may contain anything, also the role words), role, then the saved addresses (ip:port, [v6]:port)
SAVED_DEVICE_RE = re.compile(
    r'^(?P<id>[0-9a-f]{64})\s+(?P<name>.+)\s+(?P<role>my computer|trusted)(?:\s+\S*:\d+)*\s*$')


def parse_devices(text):
    """Device list from `devices`: with a lobby or the service running `<name> <status> <id>`, else the saved
    list `<id>  <name> <my computer|trusted> <addresses>` (status unknown, shown as offline)."""
    out = []
    for line in strip_noise(text).split('\n'):
        m = SAVED_DEVICE_RE.match(line.strip())
        if m:
            out.append({'id': m.group('id'), 'name': m.group('name').strip(), 'status': 'offline', 'rtt_ms': None,
                        'my_computer': m.group('role') == 'my computer', 'listed': True, 'asking': None})
            continue
        m = DEVICE_LINE_RE.match(line)
        if m:
            # this format also lists temporary devices and gives no role: whether it is listed is unknown
            out.append({'id': m.group('id'), 'name': m.group('name').strip(), 'status': m.group('status'),
                        'rtt_ms': None, 'my_computer': None, 'listed': None, 'asking': None})
    return out


def parse_code(text):
    """Connection code text from `ctl code`, or None."""
    body = _strip_ok(text)
    if body is None:
        body = strip_noise(text)
    for line in body.splitlines():
        line = line.strip()
        if line and not line.startswith('err') and not re.search(r'\s', line) and 8 <= len(line) <= 4000:
            return line
    return None


def parse_id(text):
    for line in strip_noise(text).splitlines():
        line = line.strip()
        if ID_RE.match(line):
            return line
    return None


# ---------------------------------------------------------------- release manifest (blocking; threads/workers)

def _opener(proxy):
    handlers = []
    if proxy:
        handlers.append(urllib.request.ProxyHandler({'http': proxy, 'https': proxy}))
    return urllib.request.build_opener(*handlers)


def http_get(url, proxy='', timeout=20, max_bytes=2 * 1024 * 1024, sink=None, progress=None):
    """GET an https URL. Returns the bytes, or with sink (a binary file) writes them there and returns the
    SHA-256 hex and size. Raises ValueError for a body over max_bytes, OSError for network errors."""
    if not url.startswith('https://'):
        raise ValueError(f'refusing a non-https URL: {url}')
    req = urllib.request.Request(url, headers={'User-Agent': USER_AGENT, 'Accept': '*/*'})
    with _opener(proxy).open(req, timeout=timeout) as resp:
        total = int(resp.headers.get('Content-Length') or 0)
        if total > max_bytes:
            raise ValueError('too_large')
        digest = hashlib.sha256()
        size = 0
        chunks = []
        while True:
            chunk = resp.read(256 * 1024)
            if not chunk:
                break
            size += len(chunk)
            if size > max_bytes:
                raise ValueError('too_large')
            digest.update(chunk)
            if sink is None:
                chunks.append(chunk)
            else:
                sink.write(chunk)
            if progress:
                progress(size, total)
    if sink is None:
        return b''.join(chunks)
    return digest.hexdigest(), size


# Ed25519 key that signs upstream's release manifests (UPDATE_PUBLIC_KEY_HEX in apps/remote-control/src/update.rs);
# the signed message is canonical_payload() there.
UPDATE_PUBLIC_KEY = bytes.fromhex('9690e91c5328bd0ab4199ade23d4db93a66d37c9fc83a8baeb5efee017841686')


def manifest_payload(version, sha256):
    return f'remote-control-update-v1\n{version.strip().lstrip("v")}\n{sha256.strip().lower()}\n'.encode()


# Ed25519 signature check (RFC 8032, section 5.1.7), standard library only. Verifying uses no secret, so plain
# (not constant-time) arithmetic is fine.
_P = 2 ** 255 - 19
_L = 2 ** 252 + 27742317777372353535851937790883648493
_D = -121665 * pow(121666, _P - 2, _P) % _P
_SQRT_M1 = pow(2, (_P - 1) // 4, _P)


def _edd_add(a, b):
    x1, y1, z1, t1 = a
    x2, y2, z2, t2 = b
    pa = (y1 - x1) * (y2 - x2) % _P
    pb = (y1 + x1) * (y2 + x2) % _P
    pc = 2 * t1 * t2 * _D % _P
    pd = 2 * z1 * z2 % _P
    e, f, g, h = pb - pa, pd - pc, pd + pc, pb + pa
    return (e * f % _P, g * h % _P, f * g % _P, e * h % _P)


def _edd_mul(k, pt):
    q = (0, 1, 1, 0)
    while k:
        if k & 1:
            q = _edd_add(q, pt)
        pt = _edd_add(pt, pt)
        k >>= 1
    return q


def _edd_equal(a, b):
    return (a[0] * b[2] - b[0] * a[2]) % _P == 0 and (a[1] * b[2] - b[1] * a[2]) % _P == 0


def _edd_decode(data):
    if len(data) != 32:
        return None
    y = int.from_bytes(data, 'little')
    sign = y >> 255
    y &= (1 << 255) - 1
    if y >= _P:
        return None
    x2 = (y * y - 1) * pow(_D * y * y + 1, _P - 2, _P) % _P
    if x2 == 0:
        if sign:
            return None
        x = 0
    else:
        x = pow(x2, (_P + 3) // 8, _P)
        if (x * x - x2) % _P:
            x = x * _SQRT_M1 % _P
        if (x * x - x2) % _P:
            return None
        if (x & 1) != sign:
            x = _P - x
    return (x, y, 1, x * y % _P)


_G = _edd_decode(bytes.fromhex('5866666666666666666666666666666666666666666666666666666666666666'))


def ed25519_verify(public, message, signature):
    if len(signature) != 64:
        return False
    a = _edd_decode(public)
    r = _edd_decode(signature[:32])
    s = int.from_bytes(signature[32:], 'little')
    if a is None or r is None or s >= _L:
        return False
    h = int.from_bytes(hashlib.sha512(signature[:32] + public + message).digest(), 'little') % _L
    return _edd_equal(_edd_mul(s, _G), _edd_add(r, _edd_mul(h, a)))


def validate_manifest(data, key=None):
    """{version, sha256, urls} of a release manifest whose Ed25519 signature checks out; raises ValueError."""
    if not isinstance(data, dict):
        raise ValueError('manifest is not an object')
    version = str(data.get('version', '')).strip().lstrip('v')
    sha = str(data.get('sha256', '')).strip().lower()
    raw_urls = data.get('urls')
    if not isinstance(raw_urls, list):
        raise ValueError('manifest has no URL list')
    urls = [u for u in raw_urls if isinstance(u, str) and u.startswith('https://')]
    if not VERSION_RE.match(version):
        raise ValueError(f'bad version {version!r} in the manifest')
    if not SHA_RE.match(sha):
        raise ValueError('bad sha256 in the manifest')
    if not urls:
        raise ValueError('no https download URL in the manifest')
    try:
        sig = bytes.fromhex(str(data.get('sig', '')).strip())
    except ValueError:
        sig = b''
    if not ed25519_verify(key or UPDATE_PUBLIC_KEY, manifest_payload(version, sha), sig):
        raise ValueError('the manifest signature does not check out')
    return {'version': version, 'sha256': sha, 'urls': urls}


def fetch_manifest(proxy='', timeout=20):
    """The upstream release manifest {version, sha256, urls}; tries the release download, then the GitHub API."""
    errors = []
    for url in MANIFEST_URLS:
        try:
            return validate_manifest(json.loads(http_get(url, proxy, timeout)))
        except (OSError, ValueError) as e:
            errors.append(f'{url}: {e}')
    try:
        release = json.loads(http_get(API_LATEST, proxy, timeout))
        asset = next(a for a in release.get('assets') or [] if a.get('name') == 'latest.json')
        return validate_manifest(json.loads(http_get(asset['browser_download_url'], proxy, timeout)))
    except (OSError, ValueError, StopIteration, KeyError, TypeError) as e:
        errors.append(f'{API_LATEST}: {e or "no latest.json asset"}')
    raise OSError('; '.join(errors))
