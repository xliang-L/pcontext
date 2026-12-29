"""Optional macOS compatibility checks using installed clients, with outbound networking denied."""
from pathlib import Path
import json
import os
import select
import shutil
import subprocess
import sys
import tempfile
import time

PC = str(Path(sys.argv[1]).resolve(strict=True))
CODEX = shutil.which('codex')
CLAUDE = shutil.which('claude')
DSH = shutil.which('dsh') or '/Applications/DeepSeek Harness.app/Contents/Resources/runtime/cli/bin/dsh'
REAL_HOME = Path.home()
PROTECTED = ['.claude.json', '.claude', '.codex', '.pcontext', '.t3', '.dsh', '.gemini',
             '.ssh', '.pi', '.config/opencode', '.local/share/opencode', '.cache/opencode',
             'Library/Keychains', 'Library/Application Support/Claude',
             'Library/Application Support/Codex', 'Library/Application Support/DeepSeek Harness']
POLICY = ('(version 1)(allow default)(deny network-outbound)(deny file-read* file-write* '
          + ' '.join('(subpath ' + json.dumps(str(REAL_HOME / p)) + ')' for p in PROTECTED)
          + ')(deny mach-lookup (global-name "com.apple.securityd"))')
SANDBOX = ['/usr/bin/sandbox-exec', '-p', POLICY]


def codex_tools(options):
    """Use the app server's MCP inventory without starting a model conversation."""
    child = subprocess.Popen(SANDBOX + [CODEX, 'app-server'], **options, stdin=subprocess.PIPE,
                             stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, bufsize=0)

    def request(method, params, number=None):
        packet = {'jsonrpc': '2.0', 'method': method, 'params': params}
        if number is not None:
            packet['id'] = number
        child.stdin.write(json.dumps(packet).encode() + b'\n')
        if number is None:
            return
        until = time.monotonic() + 30
        while time.monotonic() < until:
            if not select.select([child.stdout], [], [], 1)[0]:
                continue
            line = child.stdout.readline()
            if not line:
                break
            reply = json.loads(line)
            if reply.get('id') == number and 'method' not in reply:
                assert 'error' not in reply, 'Codex could not complete ' + method
                return reply['result']
        raise TimeoutError(method)

    try:
        request('initialize', {'clientInfo': {'name': 'pcontext_checks', 'version': '1.0'},
                               'capabilities': {'experimentalApi': True}}, 1)
        request('initialized', {})
        data = request('mcpServerStatus/list', {'serverName': 'pcontext'}, 2)['data']
        server = next(s for s in data if s['name'] == 'pcontext')
        assert not server.get('toolsError')
        return sorted(server['tools'])
    finally:
        child.stdin.close()
        try:
            child.wait(timeout=4)
        except subprocess.TimeoutExpired:
            child.terminate()
            child.wait(timeout=5)


def has_dsh_command(output, expected):
    # DSH's YAML dumper folds long paths at spaces. Compare the reconstructed
    # command exactly, without collapsing whitespace inside the path.
    if expected in output:
        return True
    lines = output.splitlines()
    for index, line in enumerate(lines):
        if line.strip() != 'command: >-':
            continue
        prefix = ' ' * (len(line) - len(line.lstrip()) + 2)
        chunks = []
        for part in lines[index+1:]:
            if not part.startswith(prefix):
                break
            chunks.append(part[len(prefix):])
        if ' '.join(chunks) == expected:
            return True
    return False


def verify(home):
    for name in ['.codex', '.claude', '.dsh', 'work', 'tmp']:
        (home / name).mkdir()
    env = {'HOME': str(home), 'CFFIXED_USER_HOME': str(home), 'TMPDIR': str(home / 'tmp') + '/',
           'PCONTEXT_HOME': str(home / '.pcontext'), 'CODEX_HOME': str(home / '.codex'),
           'DSH_HOME': str(home / '.dsh'), 'PATH': '/usr/bin:/bin:/usr/sbin:/sbin',
           'XDG_CONFIG_HOME': str(home / '.config'), 'CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC': '1',
           'DISABLE_AUTOUPDATER': '1', 'DISABLE_TELEMETRY': '1', 'NO_COLOR': '1', 'TERM': 'dumb'}
    options = dict(cwd=home / 'work', env=env)

    def run(*args):
        result = subprocess.run(SANDBOX + list(args), **options, capture_output=True,
                                text=True, timeout=30, check=True)
        return result.stdout + result.stderr if args[-2:] == ('mcp', 'list') else result.stdout

    run(PC, 'init')
    run(PC, 'methodology', 'add', '--title', 'Test fixtures', '--body', 'Use a disposable home.')
    if CODEX:
        run(PC, 'attach', 'codex', '--scenes', 'coding')
        info = json.loads(run(CODEX, 'mcp', 'get', 'pcontext', '--json'))
        assert info['enabled'] and info['transport']['command'] == PC
        expected = json.loads(run(PC, '--json', 'mcp', 'test', '--binding', 'codex'))['tools']
        assert sorted(expected) == codex_tools(options)
        personal={'pcontext_moments_request','pcontext_moments_propose'}
        assert not personal.intersection(expected)
        run(PC, 'attach','codex','--scenes','life-admin','--vault','ask-each-time')
        allowed=codex_tools(options)
        assert personal.issubset(allowed) and 'pcontext_vault_request' in allowed
        print("OK Codex app-server discovers both personal memory tools only after direct permission")
        run(PC, 'detach', 'codex')
        assert 'pcontext' not in [s['name'] for s in json.loads(run(CODEX, 'mcp', 'list', '--json'))]
        print('OK', run(CODEX, '--version').strip(), 'actual MCP inventory and detach', sorted(expected))
    else:
        print('SKIP Codex CLI not installed')
    if CLAUDE:
        run(PC, 'attach', 'claude-code', '--scenes', 'coding')
        result = run(CLAUDE, 'mcp', 'list')
        assert 'pcontext:' in result and PC in result
        run(PC, 'detach', 'claude-code')
        assert 'pcontext:' not in run(CLAUDE, 'mcp', 'list')
        print('OK', run(CLAUDE, '--version').strip(), 'config discovery and detach',
              '· client skipped connection in untrusted folder' if 'Not checked' in result
              else '· no model invocation tested')
    else:
        print('SKIP Claude Code CLI not installed')
    for host in ['gemini', 'pi', 'opencode']:
        executable = shutil.which(host)
        if not executable:
            print('SKIP', host, 'not installed')
            continue
        # Node-based clients may use an env shebang. Resolve node in the
        # parent and keep the child's executable search path isolated.
        command = [executable]
        with open(executable, 'rb') as client:
            if b'node' in client.read(128).split(b'\n')[0]:
                command.insert(0, shutil.which('node') or 'node')
        env.update(OPENCODE_DISABLE_AUTOUPDATE='1', OPENCODE_DISABLE_MODELS_FETCH='1',
                   XDG_DATA_HOME=str(home / '.local/share'), XDG_CACHE_HOME=str(home / '.cache'))
        run(PC, 'attach', host, '--scenes', 'coding')
        # Only the empty, temporary work directory is trusted for this process.
        # Do not persist trust or change the user's Gemini configuration.
        if host == 'gemini':
            env['GEMINI_CLI_TRUST_WORKSPACE'] = 'true'
        result = run(*command, 'mcp', 'list')
        assert 'pcontext' in result and 'connected' in result.lower() and 'disconnected' not in result.lower(), host
        if host == 'pi':
            assert 'pcontext_scenes' in result and 'pcontext_search' in result
        run(PC, 'detach', host)
        after = run(*command, 'mcp', 'list')
        assert 'no mcp servers' in after.lower(), host
        env.pop('GEMINI_CLI_TRUST_WORKSPACE', None)
        print('OK', host, 'connected over stdio and removed on detach')
    if Path(DSH).is_file():
        patch = home / '.dsh/cordis.patch.yml'
        original = '# Test overlay, kept verbatim\n[]\n'
        patch.write_text(original)
        run(PC, 'attach', 'dsh', '--scenes', 'coding')
        run(PC, 'reapply')
        for profile in ['web', 'headless']:
            result = run(DSH, '--profile', profile, '--dump-config')
            assert result.count('serverName: pcontext') == 1
            assert '@deepseek-ai/dsh-mcp-client' in result and has_dsh_command(result, PC)
            print('OK dsh', profile, 'composed overlay contains one PContext stdio client')
        run(PC, 'detach', 'dsh')
        assert patch.read_text() == original
        assert 'serverName: pcontext' not in run(DSH, '--profile', 'web', '--dump-config')
        print('OK dsh clean detach')
    else:
        print('SKIP dsh CLI not installed')


if __name__ == '__main__':
    assert sys.platform == 'darwin' and Path(SANDBOX[0]).exists()
    with tempfile.TemporaryDirectory(prefix='pcontext-clients-') as directory:
        verify(Path(directory).resolve())
