"""Builds the Windows agent MSI with WiX v3 and, on a disposable CI runner, installs it with a
canary token to show the token never reaches the MSI log or a process command line.

Run on CI only (`--install`); a development machine should only build the package.
"""
import argparse
import json
import os
import pathlib
import secrets
import shutil
import subprocess
import sys
import time

import signing

parser = argparse.ArgumentParser()
parser.add_argument('--install', action='store_true', help='install, inspect and remove the package (CI runner only)')
parser.add_argument('--signing', type=pathlib.Path, help='settings of signing.py; without them nothing is signed')
args = parser.parse_args()

root = pathlib.Path(__file__).resolve().parents[2]
work = root / 'target' / 'msi'
work.mkdir(parents=True, exist_ok=True)
wix = pathlib.Path(os.environ.get('WIX', r'C:\Program Files (x86)\WiX Toolset v3.14')) / 'bin'
if not (wix / 'candle.exe').is_file():
    raise SystemExit(f'WiX Toolset v3 not found at {wix}')
agent = root / 'target' / 'release' / 'midas-agent.exe'
tray = root / 'target' / 'release' / 'midas-tray.exe'
if not agent.is_file() or not tray.is_file():
    raise SystemExit('build the release agent first (just release)')
# CI machines have the Visual C++ runtime, a clean Windows does not; the programs must not need it.
for program in (agent, tray):
    if any(library in program.read_bytes().lower() for library in (b'vcruntime140', b'msvcp140')):
        raise SystemExit(f'{program.name} needs the Visual C++ runtime')
signer = signing.Signer(args.signing) if args.signing else None
if signer:
    # Copies, so that the build's own files stay as they were compiled.
    agent, tray = (pathlib.Path(shutil.copy(program, work)) for program in (agent, tray))
    signer.sign(agent, tray)
version = next(line.split('"')[1] for line in (root / 'Cargo.toml').read_text(encoding='utf-8').splitlines()
               if line.startswith('version = '))
source = root / 'agent' / 'agent-windows' / 'installer' / 'midas-agent.wxs'
package = work / 'midas-agent.msi'
subprocess.run([wix / 'candle.exe', '-nologo', '-arch', 'x64', '-ext', 'WixUtilExtension', f'-dVersion={version}',
                f'-dAgentPath={agent}', f'-dTrayPath={tray}', '-out', work / 'midas-agent.wixobj', source], check=True)
subprocess.run([wix / 'light.exe', '-nologo', '-ext', 'WixUtilExtension', '-out', package,
                work / 'midas-agent.wixobj'], check=True)
if signer:
    signer.sign(package)
print(f'built {package} ({package.stat().st_size // 1024} KiB)')
if not args.install:
    sys.exit(0)
if os.environ.get('GITHUB_ACTIONS') != 'true':
    raise SystemExit('--install changes the machine; it runs on CI runners only')

canary = 'midas-enroll-' + secrets.token_hex(32)
token_file = work / 'token.txt'
token_file.write_text(canary + '\n', encoding='ascii')
ca = work / 'server-ca.pem'
ca.write_text('-----BEGIN CERTIFICATE-----\nMIIBszCCAVmgAwIBAgIUQ0FOQVJZ\n-----END CERTIFICATE-----\n', encoding='ascii')
log = work / 'install.log'
data = pathlib.Path(os.environ['ProgramData']) / 'MIDAS' / 'agent'
service_log = data / 'logs' / 'agent.log'
service_log_start = service_log.stat().st_size if service_log.exists() else 0

def redact(value):
    return value.replace(canary, '[redacted]').replace(canary[13:], '[redacted]')

def verify_service(message):
    added = service_log.read_bytes()[service_log_start:].decode('utf-8', errors='replace')
    assert message in added, redact(added[-6000:])

result = subprocess.run(['msiexec', '/i', str(package), '/qn', '/l*v', str(log), 'MIDAS_SERVER=127.0.0.1',
                         'MIDAS_PORT=1', 'MIDAS_ENROLLMENT_PORT=1', f'MIDAS_SERVER_CA={ca}',
                         f'MIDAS_TOKEN_FILE={token_file}'])
text = log.read_bytes()
decoded = text.decode('utf-16', errors='ignore') if text[:2] == b'\xff\xfe' else text.decode('utf-8', errors='ignore')
if result.returncode != 0:
    print(redact(decoded[-6000:]))
    if service_log.exists():
        print(redact(service_log.read_bytes()[service_log_start:].decode('utf-8', errors='replace')[-6000:]))
    raise SystemExit(f'msiexec failed: {result.returncode}')
assert canary not in decoded and canary[13:] not in decoded, 'the token reached the MSI log'
assert str(token_file) in decoded, 'the log should name the token file, which is not secret'
config = (data / 'config.json').read_text(encoding='utf-8')
assert '127.0.0.1' in config and canary not in config, 'config written without the token'
assert json.loads(config).get('remote_support') is False, 'the installer leaves remote support off'
assert json.loads(config).get('scripts') is False, 'the installer leaves scripts off'
assert json.loads(config).get('restarts') is False, 'the installer leaves restarts off'
assert json.loads(config).get('updates') is False, 'the installer leaves updates off'
assert json.loads(config).get('applications') is False, 'the installer leaves applications off'
assert json.loads(config).get('packages') is False, 'the installer leaves packages off'
assert json.loads(config).get('terminal') is False, 'the installer leaves the terminal off'
assert json.loads(config).get('tools') is False, 'the installer leaves the tools off'
assert json.loads(config).get('domain_join') is False, 'the installer leaves domain joining off'
staged = (data / 'enrollment-token').read_text(encoding='ascii').strip()
assert staged == canary, 'the token is staged in the protected data directory'
acl = subprocess.run(['icacls', str(data / 'enrollment-token')], capture_output=True, text=True, check=True).stdout
assert 'Users' not in acl and 'Everyone' not in acl, acl
for _ in range(30):
    state = subprocess.run(['sc', 'query', 'MidasAgent'], capture_output=True, text=True).stdout
    if 'RUNNING' in state:
        break
    time.sleep(1)
assert 'RUNNING' in state, state
verify_service('service worker privileges verified')
lines = subprocess.run(['powershell', '-NoProfile', '-Command',
                        "Get-CimInstance Win32_Process | ForEach-Object { $_.CommandLine }"],
                       capture_output=True, text=True, check=True).stdout
assert canary not in lines and canary[13:] not in lines, 'the token appeared in a process command line'
run_key = r'HKLM\Software\Microsoft\Windows\CurrentVersion\Run'
startup = subprocess.run(['reg', 'query', run_key, '/v', 'MIDAS Agent'], capture_output=True, text=True)
assert startup.returncode == 0 and 'midas-tray.exe' in startup.stdout, startup.stdout
installed = pathlib.Path(os.environ['ProgramFiles']) / 'MIDAS' / 'Agent'
assert (installed / 'midas-tray.exe').is_file() and (installed / 'midas-agent.exe').is_file()
if signer:
    signing.verify(signer.publisher, installed / 'midas-tray.exe', installed / 'midas-agent.exe')
for role in ('remote-worker', 'remote-broker', 'remote-privileged-worker', 'remote-consent'):
    result = subprocess.run([installed / 'midas-agent.exe', role], capture_output=True, timeout=10)
    # 0x22: identity refused; 0x23: no service-provided startup locator. Neither touches a pipe.
    assert result.returncode in (0x22, 0x23) and b'remote transport:' in result.stderr, (role, result)
removal = subprocess.run(['msiexec', '/x', str(package), '/qn', '/l*v', str(work / 'remove.log')])
assert removal.returncode == 0, removal.returncode
verify_service('service worker privileges restored')
assert subprocess.run(['reg', 'query', run_key, '/v', 'MIDAS Agent'], capture_output=True).returncode != 0
# 1060: the service does not exist any more; the data directory is kept on purpose.
assert subprocess.run(['sc', 'query', 'MidasAgent'], capture_output=True).returncode == 1060
print('MSI installed with a staged token that stayed out of the log and command lines, then removed')
