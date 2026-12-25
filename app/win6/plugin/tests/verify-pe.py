"""Check OBS module exports and the Windows DLL dependency boundary."""
from pathlib import Path
import hashlib, os, re, subprocess
dll = Path('dist/blur/bin/64bit/blur.dll')
data = dll.read_bytes()
def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)

def defs(path):
    return set(Path(path).read_text().split('EXPORTS')[1].strip().split())

def names(s):
    return set(re.findall(r'^  Name: (\S+)', s, re.M))

def readobj(path, imports=False):
    cmd = ['llvm-readobj', '--coff-exports']
    if imports: cmd += ['--coff-imports']
    return subprocess.check_output(cmd+[str(path)], text=True)

# The Windows loader rejects newer libobs versions even when every import resolves.
version_code = subprocess.check_output([
    'llvm-objdump', '-d', '--disassemble-symbols=obs_module_ver', str(dll)
], text=True)
require(re.search(r'(?i)movl\s+\$(?:0x1e000000|503316480),\s*%eax', version_code),
        'Unexpected OBS SDK version (expected 30.0.0)')
check = readobj(dll, True)
require("Format: COFF-x86-64" in check and "AddressSize: 64bit" in check, 'Expected x64 PE')
require(b'/Users/' not in data, 'Build paths found')
exports = set(re.findall(r'Export \{[^}]+?Name: (\S+)', check))
require(exports == defs('plugin.def'), 'Unexpected OBS module exports')
imports = {re.search(r'Name: (\S+)', s)[1].lower():set(re.findall(r'Symbol: (\S+)', s))
    for s in re.findall(r'Import \{([^}]+)\}', check)}
require(imports.get('bcrypt.dll',set()) <= {'BCryptGenRandom'}, 'Unexpected bcrypt import')
allowed={'bcrypt.dll','obs.dll','ntdll.dll','kernel32.dll','bcryptprimitives.dll','ws2_32.dll','userenv.dll','dbghelp.dll','advapi32.dll'}
require(all(d in allowed or d.startswith('api-ms-win-') for d in imports), 'Unexpected DLL dependency')
require(imports['obs.dll'] == defs('obs.def'), 'Unexpected libobs imports')
for name in ('en-US','ko-KR'):
    locale = dll.parents[2]/'data'/'locale'/(name+'.ini')
    require(locale.read_bytes() == (Path('data/locale') / locale.name).read_bytes(), 'Outdated locale')
    labels = locale.read_text(encoding='utf-8')
    require('Name="blur · ' in labels and '0.6.23' in labels, 'Outdated filter name')
    for key in ('PersonalModel', 'DefaultModel'):
        require(key + '="' in labels, 'Missing model state')
print(f'PASS Windows x64: {len(exports)} module exports. Only Windows system DLLs + obs.dll.')
print(f'{hashlib.sha256(data).hexdigest()}  {dll}')
lib = Path(os.environ.get('OBS_WINDOWS_DLL', 'scratch/obs.dll'))
if lib.exists():
    versions = {
        '34d3213b1ed9386cb0c2072fafb8946b2fced699f22219c496fcaba5bf1de6bb': '33.0.1',
        '1bba71fc4436b22473300549aba3d0c39572c153d94006159320645770482694': '32.0.0',
    }
    versions['b37acaa277a5de8da2fc7c92258e7b92e0966280dbaea47b9369fb5fce134998'] = '32.0.2'
    version = versions.get(hashlib.sha256(lib.read_bytes()).hexdigest())
    require(version, 'Unknown OBS Windows x64 obs.dll')
    missing = imports['obs.dll'] - names(readobj(lib))
    require(not missing, 'Unresolved libobs names: '+str(missing))
    print(f"PASS OBS Studio {version} Windows x64: all {len(imports['obs.dll'])} imported functions exported by the official obs.dll.")
else:
    print('Optional comparison against OBS_WINDOWS_DLL was skipped.')
