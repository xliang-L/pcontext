"""Check a larger synthetic library. Times are illustrative, and have no pass/fail cutoff."""
import http.cookiejar
import json
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import time
import urllib.parse
import urllib.request


def exercise(exe, home):
    store = home / '.pcontext'
    env = {'HOME': str(home), 'PCONTEXT_HOME': str(store), 'PATH': '/usr/bin:/bin'}

    def run(*args):
        cmd = [exe, *args]
        return subprocess.run(cmd, text=True, capture_output=True, check=True, cwd=home,
                              env=env, timeout=25).stdout

    run('init')
    run('memory', 'add', '--id', 'sample', '--title', '采集示例', '--scenes', 'coding',
        '--body', '真实开发项目下每次变更都要提前备份数据并演练回滚。')
    src = (store / 'memories/sample.md').read_text()
    for index in range(1, 1000):
        record = src.replace('id: sample', f'id: item-{index}').replace('采集示例', f'采集样本第{index}份')
        if index in [507, 888]:
            record = record.replace('真实开发', '部署前核对配额的真实开发')
        assert f'id: item-{index}' in record
        (store / 'memories' / f'item-{index}.md').write_text(record)
    run('memory', 'add', '--title', '私有示例', '--body', '私人购物车，请勿共享。',
        '--scenes', 'life-admin', '--id', 'private')
    for tool in ['codex', 'dsh', 'claude-code', 'antigravity']:
        run('attach', tool, '--scenes', 'coding', '--max-tokens', '1200')
    proc = subprocess.Popen([exe, 'web', '--no-open', '--port', '0'], cwd=home, env=env,
                            stdout=subprocess.PIPE, text=True)
    try:
        proc.stdout.readline()
        url = proc.stdout.readline().strip().split()[-1]
        base = url.split('/auth?')[0]
        op = urllib.request.build_opener(urllib.request.ProxyHandler({}),
            urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
        op.open(url, timeout=5).read()

        def get(route):
            with op.open(base + '/api/' + route, timeout=25) as response:
                return json.load(response)

        times = {}
        for tag, query, count in [('overview', '', None), ('rare', '核对配额', 2),
                                  ('short', '备份', 25), ('excluded', '购物车', 0)]:
            samples = []
            route = 'search?scenes=coding&q=' + urllib.parse.quote(query) if query else 'overview'
            for _ in range(5):
                start = time.perf_counter()
                data = get(route)
                samples.append(round((time.perf_counter() - start) * 1000, 1))
                if count is not None:
                    assert len(data['hits']) == count
                else:
                    assert data['counts']['memories'] == 1001
                    assert data['counts']['out_of_sync'] == 0
                    assert len(data['binding_budgets']) == 4
                    assert all(v['used'] <= 1200 for v in data['binding_budgets'].values())
            times[tag] = samples
        # A request-scoped read must not hide changes made from another process.
        run('methodology', 'add', '--id', 'change', '--title', '变更检查', '--body', '每次都要确认最新版本。')
        assert get('overview')['counts']['out_of_sync'] == 4
        run('reapply')
        assert get('overview')['counts']['out_of_sync'] == 0
        if 'recall' in run('--help'):
            # A cold process for each event, including scope checks and parsing
            # the library. Inspect the delivered context, not just elapsed time.
            run('attach', 'codex', '--scenes', 'coding', '--recall', 'true')
            events = []
            for i in range(12):
                start = time.perf_counter()
                payload = json.dumps({'session_id': str(i), 'hook_event_name': 'UserPromptSubmit',
                                      'cwd': str(home), 'prompt': '核对配额'})
                response = subprocess.run([exe, 'hook', '--binding', 'codex'], input=payload, env=env,
                                          cwd=home, timeout=5, text=True, capture_output=True, check=True)
                events.append(round((time.perf_counter() - start) * 1000, 1))
                text = json.loads(response.stdout)['hookSpecificOutput']['additionalContext']
                assert '核对配额' in text and '私人购物车' not in text
            times['cold_hook'] = events
        return times
    finally:
        proc.terminate()
        proc.wait(timeout=5)


if __name__ == '__main__':
    programs = [Path(p).resolve(strict=True) for p in sys.argv[1:]] or [Path('target/release/pcontext').resolve()]
    measurements = [{} for _ in programs]
    rounds = 3 if len(programs) > 1 else 1
    for number in range(rounds):
        order = list(range(len(programs)))
        if number % 2:
            order.reverse()
        for index in order:
            with tempfile.TemporaryDirectory(prefix='pc-scale-') as folder:
                result = exercise(programs[index], Path(folder).resolve())
            for tag, values in result.items():
                measurements[index].setdefault(tag, []).extend(values)
    print(json.dumps([{'binary': index + 1, 'milliseconds': data,
                       'medians': {k: statistics.median(v) for k, v in data.items()}}
                      for index, data in enumerate(measurements)], indent=2))
