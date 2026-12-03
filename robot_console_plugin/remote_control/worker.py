"""Job worker of the remote_control plugin (plugin interface v1 worker protocol; standard library only).

  install   download remote-control.exe named by the upstream release manifest, check its SHA-256, place it
  update    remote-control.exe update -y (the program's own updater)
  service   install-service / uninstall-service through an elevated start (UAC prompt on the desktop)

Usage: python worker.py <job folder>   (input.json there; progress as JSON lines on stdout)
"""
import importlib.util
import json
import os
import sys
import time

PLUGIN_DIR = os.path.dirname(os.path.abspath(__file__))
_spec = importlib.util.spec_from_file_location('remote_control_rcwin', os.path.join(PLUGIN_DIR, 'backend', 'rcwin.py'))
rcwin = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(rcwin)

ERROR_CANCELLED = 1223            # Win32 ERROR_CANCELLED: the user declined the UAC prompt
# Exit codes from Windows reach Linux cut to 8 bits, so a declined prompt is reported by this line instead
UAC_MARKER = 'RC_PLUGIN_UAC_DECLINED'
SERVICE_TIMEOUT = 300
UPDATE_TIMEOUT = 600


class JobError(Exception):
    def __init__(self, code, **params):
        super().__init__(code)
        self.code = code
        self.params = params


def progress(value, phase):
    print(json.dumps({'progress': round(max(0.0, min(1.0, value)), 4), 'phase': phase}), flush=True)


def write_json(path, data):
    tmp = path + '.tmp'
    with open(tmp, 'w', encoding='utf-8') as f:
        json.dump(data, f, ensure_ascii=False)
    os.replace(tmp, path)


def remove(path):
    try:
        os.remove(path)
    except OSError:
        pass


# ---------------------------------------------------------------- install

def download(manifest, job_dir, proxy):
    """Downloads the exe into the job folder; returns (path, size). Tries the manifest URLs in order."""
    part = os.path.join(job_dir, 'remote-control.exe.download')
    errors = []
    last = [0.0]

    def report(size, total):
        now = time.monotonic()
        if now - last[0] >= 0.3:
            last[0] = now
            share = size / total if total else min(0.95, size / (30 * 1024 * 1024))
            progress(0.05 + 0.80 * share, 'download')

    for url in manifest['urls']:
        try:
            with open(part, 'wb') as sink:
                sha, size = rcwin.http_get(url, proxy, timeout=60, max_bytes=rcwin.MAX_EXE_BYTES, sink=sink,
                                           progress=report)
        except ValueError as e:
            remove(part)
            if str(e) == 'too_large':
                raise JobError('too_large', url=url) from None
            errors.append(f'{url}: {e}')
            continue
        except OSError as e:
            remove(part)
            errors.append(f'{url}: {e}')
            print(f'download failed: {url}: {e}', file=sys.stderr, flush=True)
            continue
        progress(0.88, 'verify')
        if sha != manifest['sha256']:
            remove(part)
            raise JobError('checksum_mismatch', expected=manifest['sha256'], actual=sha, url=url)
        return part, size
    raise JobError('download_failed', detail='; '.join(errors)[-400:], url=manifest['urls'][-1])


def publish(part, target, folder_win):
    """Moves the staged exe into place without replacing an exe that appeared there meanwhile."""
    try:
        os.link(part, target)             # fails when target exists: no overwrite
        remove(part)
        return
    except FileExistsError:
        remove(part)
        raise JobError('already_installed', path=folder_win.rstrip('\\') + '\\' + rcwin.EXE_NAME) from None
    except OSError as e:
        # no hard links here (Windows drives in WSL have them): a rename could replace an exe placed meanwhile
        remove(part)
        raise JobError('download_failed', detail=f'cannot place the exe in {folder_win} without overwriting: {e}'
                       [-400:], url='') from None


def install(params, job_dir):
    proxy = params.get('proxy') or ''
    folder_wsl = params['install_dir_wsl']
    folder_win = params['install_dir_win']
    progress(0.0, 'manifest')
    try:
        manifest = rcwin.fetch_manifest(proxy, 20)
    except OSError as e:
        raise JobError('download_failed', detail=str(e)[-400:], url=rcwin.MANIFEST_URLS[0]) from None
    print(f'release {manifest["version"]}, sha256 {manifest["sha256"]}', flush=True)
    progress(0.05, 'download')
    local, size = download(manifest, job_dir, proxy)
    progress(0.92, 'place')
    target = os.path.join(folder_wsl, rcwin.EXE_NAME)
    part = target + '.part'
    try:
        os.makedirs(folder_wsl, exist_ok=True)
        remove(part)                      # a stale one (or a link someone left there): unlinked, never followed
        fd = os.open(part, os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, 'O_NOFOLLOW', 0), 0o755)
        with open(local, 'rb') as src, os.fdopen(fd, 'wb') as dst:
            while True:
                chunk = src.read(1024 * 1024)
                if not chunk:
                    break
                dst.write(chunk)
    except OSError as e:
        remove(part)
        remove(local)
        raise JobError('download_failed', detail=f'cannot write {folder_win}: {e}'[-400:], url='') from None
    remove(local)
    publish(part, target, folder_win)
    version = manifest['version']
    try:
        code, out, _ = rcwin.run_sync([target, '--version'], 20)
        version = rcwin.parse_version(out) or version if code == 0 else version
    except (OSError, TimeoutError) as e:
        print(f'installed, but --version failed: {e}', file=sys.stderr, flush=True)
    progress(1.0, 'place')
    return {'path_win': folder_win.rstrip('\\') + '\\' + rcwin.EXE_NAME, 'version': version,
            'sha256': manifest['sha256'], 'size': size}


# ---------------------------------------------------------------- update

def version_of(exe):
    try:
        code, out, _ = rcwin.run_sync([exe, '--version'], 20)
    except (OSError, TimeoutError):
        return None
    return rcwin.parse_version(out) if code == 0 else None


def update(params, job_dir):
    exe = params['exe_wsl']
    before = version_of(exe)
    progress(0.1, 'updating')
    try:
        code, out, err = rcwin.run_sync([exe, 'update', '-y'], UPDATE_TIMEOUT)
    except TimeoutError:
        raise JobError('timeout') from None
    except OSError as e:
        raise JobError('update_failed', detail=str(e)[-400:]) from None
    text = rcwin.strip_noise(out + ('\n' + err if err.strip() else ''))
    print(text, flush=True)
    if code != 0:
        raise JobError('update_failed', detail=rcwin.short(err or out))
    # the updater may restart the program; give the new exe a moment before asking its version
    after = None
    for _ in range(10):
        after = version_of(exe)
        if after:
            break
        time.sleep(1)
    progress(1.0, 'updating')
    return {'before': before, 'after': after, 'output': text[-4000:]}


# ---------------------------------------------------------------- service

def service_script(action, exe_win):
    """PowerShell text that starts `remote-control.exe install-service|uninstall-service` elevated and exits
    with its exit code, or prints UAC_MARKER (and exits 3) when the UAC prompt is declined."""
    # $env:APPDATA is read by this (not elevated) PowerShell, so the key path is the user's even when another
    # administrator approves the prompt; upstream's lobby passes the same --from-lobby for both actions
    verb = 'install-service' if action == 'install' else 'uninstall-service'
    args = (f"('{verb} --from-lobby \"' + (Join-Path $env:APPDATA 'remote-control\\device.key') + '\"')")
    return rcwin.ps_script(
        'try { '
        f'$p = Start-Process -FilePath {rcwin.ps_quote(exe_win)} -ArgumentList {args} '
        '-Verb RunAs -Wait -PassThru -WindowStyle Hidden; exit $p.ExitCode '
        '} catch { '
        '$e = $_.Exception; '
        'while ($e -and -not ($e -is [System.ComponentModel.Win32Exception])) { $e = $e.InnerException }; '
        f'if ($e -and $e.NativeErrorCode -eq {ERROR_CANCELLED}) {{ Write-Output {rcwin.ps_quote(UAC_MARKER)}; exit 3 }}; '
        '[Console]::Error.WriteLine($_.Exception.Message); exit 1 }')


def service(params, job_dir):
    action = params['action']
    if action not in ('install', 'uninstall'):
        raise JobError('bad_request', detail='action must be install or uninstall')
    progress(0.1, 'waiting_uac')
    argv = [params['powershell'], '-NoProfile', '-NonInteractive', '-Command',
            service_script(action, params['exe_win'])]
    try:
        code, out, err = rcwin.run_sync(argv, SERVICE_TIMEOUT)
    except TimeoutError:
        raise JobError('timeout') from None
    except OSError as e:
        raise JobError('service_failed', exit_code=-1, detail=str(e)[-400:]) from None
    if UAC_MARKER in out:
        raise JobError('uac_declined')
    text = rcwin.strip_noise(out + ('\n' + err if err.strip() else ''))
    if text:
        print(text, flush=True)
    if code != 0:
        raise JobError('service_failed', exit_code=code, detail=rcwin.short(err or out) or '–')
    progress(1.0, 'waiting_uac')
    return {'action': action, 'exit_code': code}


KINDS = {'install': install, 'update': update, 'service': service}


def main(job_dir):
    with open(os.path.join(job_dir, 'input.json'), encoding='utf-8') as f:
        job = json.load(f)
    kind = job.get('kind')
    try:
        if kind not in KINDS:
            raise JobError('bad_request', detail=f'unknown job kind {kind}')
        result = KINDS[kind](job.get('params') or {}, job_dir)
    except JobError as e:
        write_json(os.path.join(job_dir, 'error.json'), {'code': f'plugin.remote_control.{e.code}', 'params': e.params})
        print(f'failed: {e.code} {e.params}', file=sys.stderr, flush=True)
        return 1
    write_json(os.path.join(job_dir, 'result.json'), result)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else os.getcwd()))
