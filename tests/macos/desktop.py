"""Launch packaged PContext in a private profile and interact only with its PID."""
import contextlib
import http.cookiejar
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time
import uuid
import urllib.request


@contextlib.contextmanager
def running(command, env, cwd):
    child = subprocess.Popen(command, env=env, cwd=cwd, stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL)
    try:
        yield child
    finally:
        if child.poll() is None:
            child.terminate()
            try:
                child.wait(timeout=4)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait(timeout=5)


def ready(child, condition, timeout=12):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        assert child.poll() is None, 'Test process exited unexpectedly'
        if condition():
            return
        time.sleep(0.1)
    raise TimeoutError('Desktop service did not become ready')


def verify(package, home, shared, helper, output):
    cli = package / 'pcontext'
    desktop = package / 'PContext.app/Contents/MacOS/pcontext-desktop'
    assert cli.is_file() and desktop.is_file()
    store = home / '.pcontext'
    env = {'HOME': str(home), 'CFFIXED_USER_HOME': str(home), 'PCONTEXT_HOME': str(store),
           'PATH': '/usr/bin:/bin:/usr/sbin:/sbin', 'TMPDIR': str(home) + '/'}

    def run(*args):
        return subprocess.run([cli, *args], cwd=home, capture_output=True, env=env,
                              timeout=12, text=True, check=True).stdout

    # Simulate opening Finder with a minimal PATH and a user-local CLI.
    fixture = Path(__file__).resolve().parents[1] / 'cli/fixture_native.py'
    codex = home / '.local/bin/codex'
    codex.parent.mkdir(parents=True)
    codex.write_bytes(fixture.read_bytes())
    codex.chmod(0o700)
    env['FIXTURE_NATIVE_DIR'] = str(home)
    run('init')
    config = store / 'pcontext.toml'
    (home / '.codex').mkdir()
    state = store / 'runtime/daemon.json'
    with contextlib.ExitStack() as stack:
        # Neither case uses an existing port or touches the system PContext home.
        occupied = stack.enter_context(socket.socket())
        occupied.bind(('127.0.0.1', 0))
        occupied.listen(1)
        occupied.setblocking(False)
        port = occupied.getsockname()[1]
        config.write_text(config.read_text().replace('daemon_port = 4720', f'daemon_port = {port}'))
        if shared:
            server = stack.enter_context(running([cli, 'daemon', '--port', '0'], env, home))
            ready(server, lambda: state.exists())
            initial = json.loads(state.read_text())
        app = stack.enter_context(running([desktop], env, home))
        ready(app, lambda: state.exists())
        current = json.loads(state.read_text())
        if shared:
            assert current == initial, 'Desktop must reuse the CLI service'
        assert int(current['addr'].rsplit(':', 1)[1]) != port
        base = 'http://' + current['addr']
        # WebKit consumes its launch ticket before rendering the first authenticated view.
        time.sleep(2.3)
        tickets = store / 'runtime' / current['instance']
        ready(app, lambda: not any(tickets.iterdir()))
        client = urllib.request.build_opener(urllib.request.ProxyHandler({}),
            urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
        ticket = run('web', '--no-open').strip().split()[-1]
        assert ticket.startswith(base + '/auth?ticket=')
        with client.open(ticket, timeout=5) as response:
            assert b'.wasm' in response.read()

        def request(path, body=None, method=None):
            req = urllib.request.Request(base + '/api/' + path,
                data=None if body is None else json.dumps(body).encode(),
                method=method,
                headers={'Content-Type': 'application/json'})
            with client.open(req, timeout=6) as response:
                return json.load(response)

        assert request('overview')['home'] == str(store)
        created = request('scenes', {'name': '旅行摄影', 'inherits': ['core']})['scene']
        key = created['id']
        assert created['defaults']['vault_access'] == 'deny'
        renamed = request('scenes/' + key, {'name': '出行摄影', 'expected': created}, 'PUT')['scene']
        assert renamed['id'] == key and renamed['inherits'] == ['core']
        assert next(s for s in json.loads(run('--json', 'scene', 'list')) if s['id'] == key) == renamed
        assert request('scenes/' + key + '/usage')['references'] == []
        assert request('scenes/' + key, renamed, 'DELETE')['deleted']
        assert not any(s['id'] == key for s in request('scenes')['scenes'])
        print('OK packaged scene create, rename, CLI round trip and guarded deletion')
        run('methodology', 'add', '--title', 'Packaging audit', '--body', 'Confirm the desktop fixture marker.')
        report = request('harnesses/codex/attach', {'scenes': ['coding'], 'vault': 'deny', 'recall': True})['report']
        settings = request('settings')
        assert settings['installed_cli']['codex']
        mount = next(b for b in request('overview')['bindings'] if b['harness'] == 'codex')
        trial = request('distill/preview', dict(
            text='每次上线之前都要验证数据库备份。', via='codex',
            job_id=str(uuid.uuid4()), expected_endpoint='harness://codex',
            expected_model='', expected_review=True, expected_binding_at=mount['last_projected_at']))
        assert trial['candidates'][0]['guidance']['reviewed']
        assert trial['candidates'][0]['source_model'] == 'codex'
        assert request('settings')['config']['distill'] == settings['config']['distill']
        assert not request('inbox')['candidates']
        assert [json.loads(x)['step'] for x in (home/'calls.jsonl').read_text().splitlines()] == ['extract', 'verify']
        target = home / '.codex/config.toml'
        assert report['mcp_config_path'] == str(target)
        expected = cli if shared else desktop
        assert str(expected) in target.read_text()
        events = json.loads((home / '.codex/hooks.json').read_text())['hooks']
        command = events['UserPromptSubmit'][0]['hooks'][0]['command']
        assert str(expected) in command and str(store) in command
        payload = json.dumps(dict(hook_event_name='UserPromptSubmit', prompt='Packaging audit',
                                  session_id='desktop-fixture', cwd=str(home)))
        def hook():
            return subprocess.run(['/bin/sh', '-c', command], env=env, cwd=home, input=payload,
                                  text=True, capture_output=True, timeout=4, check=True).stdout
        hint = json.loads(hook())['hookSpecificOutput']['additionalContext']
        assert 'desktop fixture marker' in hint and not hook().strip()
        assert request('learning')['lessons'][0]['stats']['shown'] == 1
        check = json.loads(run('--json', 'mcp', 'test', '--binding', 'codex'))
        assert check['ok'] and check['scope']['daemon_url'] == base
        assert check['configured_executable'] == str(expected)
        response = subprocess.run([desktop, '--home', store, 'mcp', '--binding', 'codex'],
            input='{"jsonrpc":"2.0","id":1,"method":"tools/list"}\n', env=env, cwd=home,
            capture_output=True, text=True, timeout=10, check=True)
        tools = json.loads(response.stdout)['result']['tools']
        assert sorted(t['name'] for t in tools) == sorted(check['tools'])
        assert not any(t['name'].startswith('pcontext_moments') for t in tools)
        # Exercise the packaged admin API and desktop stdio bridge together.
        request('vault/init',dict(passphrase=str(uuid.uuid4())))
        request('harnesses/codex/attach',{'scenes':['life-admin'],'vault':'ask-each-time'})
        proposal={'jsonrpc':'2.0','id':2,'method':'tools/call','params':{
            'name':'pcontext_moments_propose',
            'arguments':dict(scene='life-admin',title='A fictional hike',story='I went hiking in the hills.')}}
        reply=subprocess.run([desktop,'--home',store,'mcp','--binding','codex'],
            input=json.dumps(proposal)+'\n',env=env,cwd=home,capture_output=True,text=True,timeout=10,check=True)
        assert not json.loads(reply.stdout)['result'].get('isError')
        [pending]=request('moments')['moments']
        assert pending['pending'] and pending['policy']=='deny' and pending['origin']['source']=='agent:codex'
        assert 'fictional hike' not in (home/'.codex/AGENTS.md').read_text()
        request('vault/lock',{})
        print('OK desktop submits an encrypted private-only proposal with owner review pending',flush=True)
        label = 'shared' if shared else 'standalone'
        shot = str(output / f'desktop-{label}.png') if output else '-'
        subprocess.run([helper, str(app.pid), shot, label], timeout=12, check=True)
        try:
            conn, _ = occupied.accept()
        except BlockingIOError:
            pass
        else:
            conn.close()
            raise AssertionError('Another service received a request')
        print('OK', label, 'app, console, two-pass CLI fixture, hook delivery, deduplication and',
              len(tools), 'MCP tools', flush=True)


if __name__ == '__main__':
    assert sys.platform == 'darwin'
    folder = Path(sys.argv[1]).resolve(strict=True)
    out = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
    if out:
        out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='pcontext-app-') as temporary:
        root = Path(temporary).resolve()
        binary = root / 'window'
        subprocess.run(['swiftc', Path(__file__).with_name('Window.swift'), '-o', binary], check=True)
        for mode in (False, True):
            profile = root / ('shared' if mode else 'standalone')
            profile.mkdir()
            verify(folder, profile, mode, binary, out)
