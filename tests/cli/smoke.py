"""Exercise a shipped binary as a new user with no live settings or credentials."""
from pathlib import Path
import errno
import json
import os
import pty
import secrets
import select
import subprocess
import sys
import tempfile
import time
import termios
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer

binary = Path(sys.argv[1] if len(sys.argv) > 1 else 'target/debug/pcontext').resolve(strict=True)
checks = []


def passed(label):
    print("OK", label, flush=True)
    checks.append(label)


def hidden_input(env, args, replies):
    pid, master = pty.fork()
    if not pid:
        os.execve(str(binary), [str(binary), *args], env)
    deadline = time.monotonic() + 15
    output = bytearray()
    start = 0
    sent = 0
    try:
        while time.monotonic() < deadline:
            if select.select([master], [], [], 0.1)[0]:
                try:
                    block = os.read(master, 2048)
                except OSError as exc:
                    if exc.errno == errno.EIO:
                        break
                    raise
                if not block:
                    break
                output.extend(block)
            if sent < len(replies) and b': ' in output[start:]:
                if termios.tcgetattr(master)[3] & termios.ECHO:
                    continue
                os.write(master, replies[sent].encode() + b'\n')
                sent += 1
                start = len(output)
        else:
            raise TimeoutError('Prompt did not finish')
    finally:
        os.close(master)
        child, status = os.waitpid(pid, os.WNOHANG)
        if not child:
            _, status = os.waitpid(pid, 0)
    assert sent == len(replies) and os.waitstatus_to_exitcode(status) == 0, 'Prompt failed'
    assert all(value.encode() not in output for value in replies), 'Hidden value was echoed'


def test(root):
    work = root / 'work' / '项目 with spaces'
    work.mkdir(parents=True)
    home = root / 'hub with spaces'
    env = {'HOME': str(root), 'PCONTEXT_HOME': str(home), 'PATH': '/usr/bin:/bin',
           'CFFIXED_USER_HOME': str(root), 'TMPDIR': str(root) + '/'}

    def cli(*args, extra=None, ok=True, data=None):
        child = subprocess.run([binary, *args], env={**env, **(extra or {})}, cwd=root,
                               text=True, input=data or '', capture_output=True, timeout=30)
        assert (child.returncode == 0) == ok, (args[0], child.returncode, 'unexpected exit status')
        return child.stdout if ok else child.stderr

    def request(*args, **kwargs):
        return json.loads(cli('--json', *args, **kwargs))

    doctor = request('doctor')
    assert not doctor['initialized'] and doctor['web_ui_embedded']
    assert not home.exists(), 'doctor changed the empty profile'
    cli('init')
    assert len(request('scene', 'list')) == 3
    custom = request('scene', 'add', '--name', '旅行摄影', '--inherits', 'core')
    key = custom['id']
    assert custom['defaults']['vault_access'] == 'deny'
    cli('scene', 'add', key, '--name', 'Collision', ok=False)
    cli('scene', 'edit', key, '--inherits', key, ok=False)
    renamed = request('scene', 'edit', key, '--name', '旅拍', '--clear-inherits', '--token-budget', '920')
    assert renamed['name'] == '旅拍' and renamed['id'] == key and renamed['inherits'] == []
    assert renamed['token_budget'] == 920 and renamed['defaults']['vault_access'] == 'deny'
    assert request('scene', 'delete', key)['deleted']
    cli('scene', 'delete', 'core', ok=False)
    assert len(request('scene', 'list')) == 3
    passed('named scenes, stable IDs, inheritance validation, rename and safe deletion')
    rule = ('methodology', 'add', '--id', 'db-migration', '--title', '数据库迁移',
            '--body', '任何生产环境迁移前都要验证备份，并演练回滚。', '--scenes', 'coding')
    cli(*rule)
    cli(*rule, ok=False)
    cli('memory', 'add', '--title', '日常习惯', '--body', '我的偏好是全栈开发中的 Rust 与 TypeScript。')
    for word in ['备份', '生产环境', '回滚', '全栈开发', 'Rust']:
        assert request('memory', 'search', word), word
    assert not request('memory', 'search', '生产环境', '--scenes', 'life-admin')
    cli('methodology', 'archive', 'db-migration')
    status = request('status')
    assert status['methodologies'] == 0 and status['archived_methodologies'] == 1
    cli('methodology', 'archive', 'db-migration', '--unarchive')
    passed('fresh home, doctor, Chinese search, scope, active counts and duplicate prevention')

    original = b'Existing instruction  \r\n\r\n'
    config = root / '.codex/config.toml'
    instructions = root / '.codex/AGENTS.md'
    config.parent.mkdir()
    config.write_text('# keep this comment\nmodel="demo"\n')
    instructions.write_bytes(original)
    cli('attach', 'codex', '--scenes', 'coding', '--dry-run')
    assert instructions.read_bytes() == original and 'pcontext' not in config.read_text()
    cli('scene', 'add', 'film', '--name', '旅拍', '--vault', 'ask-each-time')
    cli('attach', 'codex', '--scenes', 'coding', '--vault', 'ask-each-time',
        '--vault-scenes', 'film', ok=False)
    cli('attach', 'codex', '--scenes', 'coding,film', '--vault', 'ask-each-time',
        '--vault-scenes', 'film')
    cli('scene', 'delete', 'film', ok=False)
    cli('attach', 'codex', '--scenes', 'coding', '--vault', 'ask-each-time')
    assert request('scene', 'delete', 'film')['deleted']
    passed('CLI grants require a direct mount and disconnecting releases scene dependencies')
    cli('attach', 'codex', '--scenes', 'coding')
    assert str(binary) in config.read_text() and 'keep this comment' in config.read_text()
    assert '数据库迁移' in instructions.read_text()
    result = request('mcp', 'test', '--binding', 'codex')
    assert result['ok'] and result['scope']['daemon_url'] is None
    assert 'pcontext_search' in result['tools'] and 'pcontext_vault_request' not in result['tools']
    queries = [
        {'jsonrpc': '2.0', 'id': i, 'method': 'tools/call', 'params': {
            'name': 'pcontext_search', 'arguments': {'query': q}}}
        for i, q in enumerate(['生产环境', '备份'], 1)
    ]
    output = cli('mcp', '--binding', 'codex', data=''.join(json.dumps(q)+'\n' for q in queries))
    assert all('db-migration' in x for x in output.splitlines()) and len(output.splitlines()) == 2
    passed('dry run, actual TOML and Markdown projection, stdio handshake and search')

    path = work / 'AGENTS.md'
    cli('scan', '--workspace', str(work.parent))
    operation = ('project', 'attach', str(path), '--scenes', 'coding')
    assert '数据库迁移' in cli(*operation, '--dry-run')
    assert not path.exists()
    cli(*operation)
    assert '数据库迁移' in path.read_text() and 'pcontext_memory_propose' not in path.read_text()
    assert not (work / '.codex').exists()
    path.write_text(path.read_text().replace('数据库迁移', '外部改动'))
    assert any('Project' in issue for issue in request('doctor')['issues'])
    cli('reapply')
    assert not request('doctor')['issues']
    assert '数据库迁移' in path.read_text()
    cli('project', 'detach', str(path))
    assert not path.exists()
    passed('registered workspace, paths with spaces, project preview and isolated detach')

    src = root / '.claude/skills/review'
    (src / 'scripts').mkdir(parents=True)
    (src / 'SKILL.md').write_text('---\nname: review\ndescription: Existing\n---\n\nBefore\n')
    (src / 'scripts/check.sh').write_text('echo sample')
    cli('skill', 'adopt', '--source', str(src), '--take-over')
    assert src.is_symlink()
    new_body = work / 'body.md'
    new_body.write_text('Use the new procedure.')
    cli('skill', 'edit', 'review', '--body-file', str(new_body))
    cli('reapply')
    assert 'new procedure' in (src / 'SKILL.md').read_text()
    assert 'new procedure' in (root / '.codex/skills/review/SKILL.md').read_text()
    assert (src / 'scripts/check.sh').read_text() == 'echo sample'
    cli('skill', 'release', str(src))
    assert not src.is_symlink() and 'Before' in (src / 'SKILL.md').read_text()
    passed('takeover, editing a bundle, propagation and restoration of original source')

    sessions = root / '.dsh/sessions/fixtures'
    sessions.mkdir(parents=True)
    session = sessions / 'events.jsonl'
    session.write_text(json.dumps({'role': 'user', 'content': '工作流：检查数据库备份，再进入部署步骤。'}))
    assert 'Configure a model' in cli('sync', '--offline', ok=False)
    assert request('inbox', 'list') == []

    class Provider(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            assert self.headers.get('Authorization') != 'Bearer should-not-be-used'
            payload = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
            user = json.loads(payload['messages'][1]['content'])['user_messages'][0]
            candidate = dict(title='部署检查', kind='skill', scenes=['coding'], skill_name='release-check',
                             body='检查数据库备份，再进入部署步骤。', evidence=user, useful=True)
            body = json.dumps({'choices':[{'message':{'content':json.dumps({'candidates':[candidate]})}}]}).encode()
            self.send_response(200)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    with HTTPServer(('127.0.0.1', 0), Provider) as provider:
        worker = threading.Thread(target=provider.serve_forever,daemon=True)
        worker.start()
        model = dict(PCONTEXT_LLM_BASE_URL=f'http://127.0.0.1:{provider.server_port}/v1',
                     PCONTEXT_LLM_API_KEY='test-only', PCONTEXT_LLM_MODEL='fixture')
        local = dict(PCONTEXT_LLM_BASE_URL=model['PCONTEXT_LLM_BASE_URL'],
                     PCONTEXT_LLM_MODEL='fixture', DEEPSEEK_API_KEY='should-not-be-used')
        remote = dict(model, PCONTEXT_LLM_BASE_URL='https://example.invalid/v1')
        assert 'requires a local model' in cli('sync', '--use-env', '--offline', extra=remote, ok=False)
        preview = request('sync', '--offline', '--use-env', '--dry-run', extra=local)
        assert preview['candidates_queued'] == 1 and request('inbox', 'list') == []
        incoming = request('sync', '--use-env', extra=model)['candidates'][0]
        assert incoming['source_quote'] and incoming['source_model']=='fixture'
        assert request('inbox', 'approve', incoming['id'])['target'] == 'skill'
        assert request('sync', '--use-env', '--rescan',extra=model)['candidates_queued'] == 0
        cli('inbox', 'approve', incoming['id'], ok=False)
        provider.shutdown()
        worker.join()
    passed('no-model refusal, model preview, source evidence, skill approval and deduplication')

    passphrase, value, backup_pass = (secrets.token_urlsafe(18) for _ in range(3))
    hidden_input(env, ['vault', 'init'], [passphrase, passphrase])
    secret_env = {'PCONTEXT_VAULT_PASSPHRASE': passphrase}
    hidden_input({**env, **secret_env}, ['vault', 'add-record', 'demo', '--label', 'Demo',
                                         '--field', 'account'], [value])
    cli('vault', 'edit', 'demo', '--label', 'Updated', extra=secret_env)
    assert request('vault', 'list', extra=secret_env)[0]['label'] == 'Updated'
    reveal = ('vault', 'reveal', 'demo', '--field', 'account')
    assert 'allow-non-tty' in cli(*reveal, extra=secret_env, ok=False)
    assert request(*reveal, '--allow-non-tty', extra=secret_env) == {'account': value}
    cli('scene', 'delete', 'life-admin', ok=False)
    cli('vault', 'add-record', 'demo', '--label', 'Duplicate', extra=secret_env, ok=False)
    assert request('vault', 'list', extra=secret_env)[0]['policy'] == 'deny'
    photo = root / 'private-filename.png'
    photo.write_bytes(b'fixture bytes')
    meta = request('vault','add-asset','trip',str(photo),'--label','Photo',extra=secret_env)
    assert meta['policy']=='deny' and meta['blob_filename']=='image.png'
    assert 'private-filename' not in json.dumps(request('vault','list', extra=secret_env))
    passed('no-echo PTY input, private defaults, encrypted attachments, explicit reveal and scene guards')

    archive = root / 'trial.pctx.enc'
    dest = root / 'new hub'
    transfer = {'PCONTEXT_BACKUP_PASSPHRASE': backup_pass}
    cli('export', str(archive), extra={**secret_env, **transfer})
    assert value.encode() not in archive.read_bytes()
    cli('import', str(archive), '--verify', extra=transfer)
    cli('--home', str(dest), 'import', str(archive), extra=transfer)
    cli('--home', str(dest), 'import', str(archive), extra=transfer, ok=False)
    assert not list((dest / 'bindings').glob('*.toml'))
    restored_env = {'PCONTEXT_VAULT_PASSPHRASE': backup_pass}
    assert request('--home', str(dest), *reveal, '--allow-non-tty', extra=restored_env)['account'] == value
    assert len(request('--home',str(dest),'vault','list',extra=restored_env))==2
    assert (dest / 'skills/review/scripts/check.sh').read_text() == 'echo sample'
    assert request('--home', str(dest), 'memory', 'search', '回滚')
    passed('encrypted export, verification, clean restore and separate unlock passphrase')
    cli('detach', 'codex')
    assert instructions.read_bytes() == original and 'mcp_servers.pcontext' not in config.read_text()
    assert request('doctor')['bindings_count'] == 0
    passed('detach preserves original instruction bytes and removes managed entries')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory(prefix='pcontext-cli-') as folder:
        test(Path(folder).resolve())
    print(f'{len(checks)} CLI scenarios passed')
