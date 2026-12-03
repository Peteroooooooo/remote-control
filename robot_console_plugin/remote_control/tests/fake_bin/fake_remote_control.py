#!/usr/bin/env python3
"""Stand-in for remote-control.exe in the tests (copied under that name). Behaviour comes from $FAKE_RC_DIR/mode.json; every call is
appended to $FAKE_RC_DIR/calls.jsonl."""
import json
import os
import sys

d = os.environ['FAKE_RC_DIR']
with open(os.path.join(d, 'calls.jsonl'), 'a', encoding='utf-8') as f:
    f.write(json.dumps(sys.argv[1:]) + '\n')
try:
    with open(os.path.join(d, 'mode.json'), encoding='utf-8') as f:
        mode = json.load(f)
except OSError:
    mode = {}

ME = 'b' * 64
PHONE = 'f' * 64
PC = 'c' * 64
names = {PHONE: 'HUAWEI ICL-AL20', PC: 'PETER'}
devices = mode.get('devices', {
    PHONE: {'listed': False, 'auto': False, 'asking': 'in'},
    PC: {'listed': True, 'auto': False, 'asking': '-'},
})
args = sys.argv[1:]
cmd = args[0] if args else ''
if args[:2] == ['ctl', '--']:
    del args[1]

if cmd == '--version':
    print('remote-control ' + mode.get('version', '0.3.5'))
elif cmd == 'id':
    print(ME)
elif cmd == 'service-status':
    print('service: ' + mode.get('service', 'Running'))
    print('command: D:\\AI\\remote-control.exe service --key C:\\x\\device.key')
elif cmd == 'ctl' and args[1:2] == ['peek']:
    if not mode.get('node', True):
        print('remote-control: Remote Control is not running', file=sys.stderr)
        sys.exit(1)
    lines = [
        f'ok\tme\t{ME}\t1',
        'settings\tLEONHART\t\t1\t1\t0\t1\t1\tauto\t0',
        'relay\thttps://relay.example:7843/\thome\t',
    ]
    for device_id, device in devices.items():
        name = device.get('name') or names[device_id]
        status, rtt = ('online', '69.2') if device_id == PHONE else ('offline', '0.0')
        lines.append(f'dev\t{device_id}\t{int(device["listed"])}\t{int(device["auto"])}\t-\t{status}\t{rtt}'
                     f'\t0\t0\t{name}\t{device["asking"]}')
    if mode.get('code'):
        lines.append(f'code\t0123456789abcdef\t60\t{mode["code"]}')
    print('\n'.join(lines))
elif cmd == 'ctl' and args[1:2] == ['code']:
    if not mode.get('node', True):
        print('remote-control: not running', file=sys.stderr)
        sys.exit(1)
    print('ok\t' + mode.get('code', 'rc1TESTCODE'))
elif cmd == 'ctl' and args[1:2] == ['revoke']:
    print('ok\t')
elif cmd == 'ctl' and args[1] in ('agree', 'refuse', 'remember', 'cancel-remember', 'rename', 'auto', 'remove'):
    action, device_id = args[1:3]
    if not mode.get('node', True) or mode.get('offline_on') == action:
        print('remote-control: not running', file=sys.stderr)
        sys.exit(1)
    error = mode.get('ctl_err')
    if isinstance(error, dict):
        error = error.get(action)
    device = devices.get(device_id)
    if action == 'remember' and device is None:
        error = error or 'The other device is no longer available'
    if action == 'agree' and (device is None or device['asking'] != 'in'):
        error = error or 'The request is no longer active'
    if error:
        print(f'err\t{error}')
        sys.exit(0)
    answer = ''
    if device is None:
        pass   # upstream remove/refuse/cancel/rename/auto are no-ops for an absent device
    elif action == 'remember' and device['listed']:
        answer = 'both'
    elif action == 'agree' or (action == 'remember' and device['asking'] == 'in'):
        device.update(listed=True, asking='-')
        if action == 'remember':
            answer = 'both'
    elif action == 'remember':
        device['asking'] = 'out'
    elif action in ('refuse', 'cancel-remember'):
        device['asking'] = '-'
    elif action == 'rename':
        device['name'] = args[3]
    elif action == 'auto':
        device['auto'] = args[3] == '1'
    elif action == 'remove':
        del devices[device_id]
    mode['devices'] = devices
    with open(os.path.join(d, 'mode.json'), 'w', encoding='utf-8') as f:
        json.dump(mode, f)
    print('ok\t' + answer)
elif cmd == 'devices':
    print('HUAWEI ICL-AL20  offline      ' + PHONE)
    print('PETER            online       ' + 'c' * 64)
elif cmd == 'set':
    if mode.get('set_fail'):
        print('\x1b[31mremote-control: bad setting\x1b[0m', file=sys.stderr)
        sys.exit(2)
    for i in range(1, len(args), 2):
        print(f'{args[i]}: ok')
elif cmd == 'update':
    print('updated to 0.3.6')
else:
    print('unknown command', file=sys.stderr)
    sys.exit(2)
