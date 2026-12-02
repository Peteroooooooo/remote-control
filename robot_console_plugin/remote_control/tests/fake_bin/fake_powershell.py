#!/usr/bin/env python3
"""Stand-in for powershell.exe in the tests (copied under that name): answers the few scripts the plugin sends."""
import json
import os
import sys

d = os.environ['FAKE_RC_DIR']
script = sys.argv[-1]
with open(os.path.join(d, 'ps_calls.jsonl'), 'a', encoding='utf-8') as f:
    f.write(json.dumps(script) + '\n')
try:
    with open(os.path.join(d, 'mode.json'), encoding='utf-8') as f:
        mode = json.load(f)
except OSError:
    mode = {}

if 'Get-CimInstance' in script:
    print('cmd:"D:\\AI\\remote-control.exe" service --key k')
    if mode.get('lobby_cmd'):
        print('cmd:' + mode['lobby_cmd'])
elif 'LOCALAPPDATA' in script:
    print(mode.get('localappdata', 'C:\\Users\\tester\\AppData\\Local'))
elif 'Get-Process' in script:
    print(mode.get('process', ''))
elif '-Verb RunAs' in script:
    code = int(mode.get('ps_exit', 0))
    if code == 1223:                       # what the real script does when the UAC prompt is declined
        print('RC_PLUGIN_UAC_DECLINED')
        sys.exit(3)
    if code != 0:
        print('service install failed', file=sys.stderr)
    sys.exit(code)
elif 'Start-Process' in script:
    sys.exit(int(mode.get('launch_exit', 0)))
