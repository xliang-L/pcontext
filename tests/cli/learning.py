"""Exercise both CLI transports and real PContext hook subprocesses entirely offline."""

import json
import sqlite3
import subprocess
import sys
import tempfile
from pathlib import Path

BINARY = Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/pcontext").resolve(
    strict=True
)
passed = []


def ok(label):
    print("OK", label, flush=True)
    passed.append(label)


# Isolated fake executables test the actual argument, stdin, schema and output contracts.
FAKE = r"""
import json, os, sys, pathlib
cmd=pathlib.Path(sys.argv[0]).name
args=sys.argv[1:]
assert os.environ['PCONTEXT_INTERNAL_DISTILL']=='1'
assert 'PCONTEXT_HOME' not in os.environ and 'PCONTEXT_VAULT_PASSPHRASE' not in os.environ
assert pathlib.Path.cwd().name.startswith('pcontext-inference-')
assert all('发布' not in a and 'NEVER' not in a for a in args)
if cmd=='codex':
    assert args[0]=='exec' and '--ephemeral' in args and '--ignore-user-config' in args and 'read-only' in args
    schema=json.loads(pathlib.Path(args[args.index('--output-schema')+1]).read_text())
else:
    assert '--no-session-persistence' in args and args[args.index('--tools')+1]=='' and '--strict-mcp-config' in args
    schema=json.loads(args[args.index('--json-schema')+1])
assert schema["additionalProperties"] is False
prompt=sys.stdin.read()
assert prompt.startswith('PCONTEXT_INTERNAL_DISTILL_V1') and 'NEVER' not in prompt and 'RAW_OUTPUT' not in prompt
data=json.loads(prompt.strip().splitlines()[-1])
mode=os.getenv('FIXTURE_MODE','')
if mode=='failure':
    print('TEST_STDERR_NEVER_SHOW',file=sys.stderr)
    raise SystemExit(1)
if 'reply' in schema['properties']:
    response={'reply':'OK'}
elif 'verdicts' in schema['properties']:
    assert 'proposals' in data and 'source' in data
    response={'verdicts':[{'index':p['index'],'classification':('observed' if 'observed_steps' in data['source'] else 'durable'),'supported':'扩大范围' not in p['title']} for p in data['proposals']]}
    if data['source'].get('session_history'):
        for verdict in response['verdicts']:
            verdict['useful']=True
    if mode=='partial': response['verdicts']=[]
elif 'observed_steps' in data:
    assert data['project_only']
    assert all(s in ['ok cargo test','ok cargo build --release','failed npm test','ok pnpm test'] for s in data['observed_steps'])
    response={'keep':True,'title':'发布前构建','trigger':'交付 Rust 构建','rationale':'完成了测试与构建','cues':['打包流程']}
else:
    messages=data['user_messages']
    rows=[]
    for s in messages:
        if '发布' in s:
            rows.append(dict(title='真机验收',kind='methodology',body=s,scenes=['coding'],scope='project',trigger='发布游戏',except_='仅做预览',evidence=s,rationale='浏览器无法代表手机',cues=['手游上架','手机实测','真机测试']))
            rows[-1]['except']=rows[-1].pop('except_')
        if '这次' in s:
            rows.append(dict(title='扩大范围',kind='methodology',body='以后全部都不需要测试。',scenes=['coding'],evidence=s))
    response={'candidates':rows}
if cmd=='codex':
    pathlib.Path(args[args.index('--output-last-message')+1]).write_text(json.dumps(response))
    print("diagnostic noise, not the answer")
else:
    print(json.dumps({'is_error':False,'structured_output':response}))
"""


def test(root):
    fake_dir = root / "bin"
    fake_dir.mkdir()
    for name in ["codex", "claude"]:
        tool = fake_dir / name
        tool.write_text("#!" + sys.executable + "\n" + FAKE)
        tool.chmod(0o700)
    home = root / "hub ; echo nope"
    env = dict(
        HOME=str(root),
        CFFIXED_USER_HOME=str(root),
        TMPDIR=str(root),
        PCONTEXT_HOME=str(home),
        PCONTEXT_VAULT_PASSPHRASE="NEVER",
        PATH=str(fake_dir) + ":/usr/bin:/bin",
    )

    def run(*args, data="", fail=False, mode="", cwd=root):
        r = subprocess.run(
            [BINARY, "--json", *args],
            input=data,
            env=dict(env, FIXTURE_MODE=mode),
            cwd=cwd,
            timeout=20,
            text=True,
            capture_output=True,
        )
        assert "TEST_STDERR_NEVER_SHOW" not in r.stderr
        assert bool(r.returncode) == fail, (
            args,
            r.returncode,
            r.stderr[:400],
            r.stdout[:330],
        )
        return json.loads(r.stdout.strip() or "{}")

    run("init")
    original = (home / "pcontext.toml").read_bytes()
    quote = "游戏发布前要真机验收，不能只看浏览器。"
    temporary = "这次演示不检查，明天照旧。"
    for provider in ["codex", "claude-code"]:
        assert run("distill", "--test", "--provider", provider)["reply"] == "OK"
        preview = run("distill", "--provider", provider, data=quote)
        assert (
            len(preview["candidates"]) == 1
            and preview["candidates"][0]["guidance"]["reviewed"]
        )
        assert run("distill", "--provider", provider, data=temporary)["filtered"] == 1
        run("distill", "--provider", provider, data=quote, mode="failure", fail=True)
        run("sync", "--provider", provider, "--offline", fail=True)
    assert (
        run("inbox", "list") == [] and original == (home / "pcontext.toml").read_bytes()
    )
    ok(
        "both existing-CLI contracts, semantic rejection, offline restriction, isolated preview"
    )
    project_a = root / "a" / "game"
    project_b = root / "b" / "game"
    for p in [project_a, project_b]:
        (p / ".git").mkdir(parents=True)

    def transcript(name, cwd):
        file = root / ".claude" / "projects" / name / "example.jsonl"
        file.parent.mkdir(parents=True, exist_ok=True)
        records = [
            ("user", quote),
            ("assistant", "NEVER_SEND_ASSISTANT"),
            ("user", temporary),
            ("user", "password=NEVER_SEND_THIS"),
            ("user", "PCONTEXT_INTERNAL_DISTILL_V1\nNEVER_SEND"),
        ]
        file.write_text(
            "\n".join(
                json.dumps(
                    {
                        "message": {"role": role, "content": content},
                        "type": role,
                        "cwd": str(cwd),
                    }
                )
                for role, content in records
            )
        )

    transcript("a", project_a)
    sync = ("sync", "--from", "claude-code", "--provider", "codex")
    for mode in ["partial", "failure"]:
        assert run(*sync, mode=mode, fail=True)["llm_failed_sessions"] == 1
        assert not run("inbox", "list")
    trial = run(*sync, "--dry-run")
    assert (
        trial["filtered"] == 1
        and trial["candidates_queued"] == 1
        and not run("inbox", "list")
    )
    result = run(*sync)
    assert (
        result["sessions_scanned"] == 1
        and result["filtered"] == 1
        and result["secrets_scrubbed"]
    )
    candidate = result["candidates"][0]
    assert (
        candidate["guidance"]["project"]["name"] == "game"
        and candidate["source_quote"] == quote
    )
    assert str(project_a) not in json.dumps(candidate, ensure_ascii=False)
    run("inbox", "approve", candidate["id"])
    assert run(*sync)["sessions_scanned"] == 0
    ok(
        "retries do not advance cursors, user-only evidence, sensitive and internal turns excluded"
    )
    base = {
        "custom": {"keep": True},
        "hooks": {
            "Stop": [],
            "PreToolUse": [],
            "UserPromptSubmit": [
                {"hooks": [{"type": "command", "command": "echo keep"}]}
            ],
        },
    }

    def attach(host):
        path = root / (
            ".codex/hooks.json" if host == "codex" else ".claude/settings.json"
        )
        path.parent.mkdir(exist_ok=True)
        path.write_text("{bad")
        args = (
            "attach",
            host,
            "--scenes",
            "coding",
            "--recall",
            "true",
            "--learn-workflows",
            "true",
        )
        run(*args, fail=True)
        assert (
            path.read_text() == "{bad"
            and not (home / "bindings" / (host + ".toml")).exists()
        )
        path.write_text(json.dumps(base))
        original = path.read_bytes()
        assert "update-hooks" in [a["kind"] for a in run(*args, "--dry-run")["actions"]]
        assert original == path.read_bytes()
        report = run(*args)
        assert quote not in Path(report["instructions_path"]).read_text()
        assert not run(*args)["backups_created"]
        hooks = json.loads(path.read_text())["hooks"]
        assert hooks["UserPromptSubmit"][0] == base["hooks"]["UserPromptSubmit"][0]
        assert (
            len(hooks["UserPromptSubmit"]) == 2
            and "Stop" in hooks
            and "PostToolUse" in hooks
        )
        return path, hooks["UserPromptSubmit"][-1]["hooks"][0]["command"]

    run("attach", "opencode", "--scenes", "coding", "--recall", "true", fail=True)
    path, cmd = attach("codex")
    cc_path, cc_cmd = attach("claude-code")
    ok(
        "invalid settings rollback, dry run, managed group coexistence, idempotent reapply"
    )

    def fire(
        event="UserPromptSubmit",
        cwd=project_a,
        sid="one",
        command=cmd,
        internal=False,
        **kwargs,
    ):
        payload = {
            "hook_event_name": event,
            "cwd": str(cwd),
            "session_id": sid,
            **kwargs,
        }
        child_env = dict(env)
        if internal:
            child_env["PCONTEXT_INTERNAL_DISTILL"] = "1"
        out = subprocess.run(
            ["/bin/sh", "-c", command],
            env=child_env,
            cwd=cwd,
            text=True,
            capture_output=True,
            input=json.dumps(payload),
            timeout=5,
            check=True,
        )
        assert out.stderr == ""
        if not out.stdout.strip():
            return ""
        data = json.loads(out.stdout)
        assert (
            set(data) == {"hookSpecificOutput"}
            and data["hookSpecificOutput"]["hookEventName"] == event
        )
        return data["hookSpecificOutput"]["additionalContext"]

    assert not fire(prompt="真机测试", cwd=project_b)
    assert not fire(prompt="发布游戏，仅做预览")
    assert not fire(prompt="真机测试", internal=True)
    assert not fire(prompt="password=NEVER_SEND and 真机测试")
    assert quote in fire(prompt="帮我检查这款手游能不能上架")
    assert not fire(prompt="真机测试")
    fire("SessionStart", source="compact")
    assert quote in fire(prompt="真机测试")
    assert quote in fire(
        "PreToolUse",
        tool_name="Bash",
        tool_input={"command": "make 真机测试"},
        sid="two",
    )
    assert quote in fire(
        "PreToolUse",
        tool_name="Edit",
        tool_input={"file_path": "真机测试.rs"},
        command=cc_cmd,
    )
    assert "真机" not in json.dumps(run("memory", "search", "真机"), ensure_ascii=False)
    assert run("recall", "--binding", "codex", "--cwd", str(project_a), "真机测试")
    assert not run("recall", "--binding", "codex", "--cwd", str(project_b), "真机测试")
    row = run("learning", "list")["lessons"][0]
    assert row["stats"]["shown"] == 4
    assert row["evidence"]["quote"] == quote and row["evidence"]["model"] == "codex"
    assert row["evidence"]["from"] == "distill:claude-code"
    run("learning", "feedback", row["version"], "harmful")
    assert run("learning", "list")["lessons"][0]["needs_review"]
    run("learning", "feedback", row["version"], "reset")
    assert not run("learning", "list")["lessons"][0]["needs_review"]
    ok(
        "project isolation, alias, exception, compaction, feedback, and no preview inflation"
    )
    transcript("b", project_b)
    second = run(*sync)["candidates"][0]
    assert second["id"] != candidate["id"]
    run("inbox", "approve", second["id"], "--update", candidate["id"], fail=True)
    run("inbox", "approve", second["id"])
    idea = run("learning", "list")["shared"][0]
    shared = run("learning", "propose", idea["version"])["queued"]
    assert not fire(sid="shared-before", cwd=root, prompt="发布游戏")
    run("inbox", "approve", shared)
    assert quote in fire(sid="shared-after", cwd=root, prompt="发布游戏")
    assert not run("learning", "list")["shared"]
    ok("same basename stays separate, cross-project reuse requires its own review")

    def tool(i, line, status=None):
        fire(
            "PostToolUse",
            sid="workflow",
            tool_use_id=str(i),
            tool_name="Bash",
            tool_input={"command": line},
            tool_response={"exit_code": status, "stdout": "RAW_OUTPUT"}
            if status is not None
            else "RAW_OUTPUT",
        )

    tool(1, "npm test")
    tool(2, "cargo test", 0)
    tool(2, "cargo test", 0)
    tool(3, "cargo test --token NEVER_SAVE", 0)
    tool(4, "cargo build --release", 0)
    fire("Stop", sid="workflow")
    steps = ("sync", "--from", "codex", "--provider", "claude-code")
    out = run(*steps, "--dry-run")
    assert out["workflows_processed"] == 1 and len(out["candidates"]) == 1
    step = run(*steps)["candidates"][0]
    assert (
        step["body"] == "1. cargo test\n2. cargo build --release"
        and step["guidance"]["origin"] == "workflow"
    )
    assert run(*steps)["workflows_processed"] == 0
    assert not fire(sid="skill-before", prompt="打包流程")
    name = run("inbox", "approve", step["id"])["id"]
    assert "cargo test" in fire(sid="skill", prompt="打包流程")
    assert not fire(sid="skill", cwd=project_b, prompt="打包流程")
    run("reapply")
    assert not (root / ".codex/skills" / name).exists()

    def mcp(method, args):
        payload = {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": method, "arguments": args},
        }
        return run("mcp", "--binding", "codex", data=json.dumps(payload) + "\n")

    assert name not in json.dumps(mcp("pcontext_skill_list", {}))
    assert "cargo test" not in json.dumps(mcp("pcontext_skill_load", {"name": name}))
    assert "cargo test" not in json.dumps(mcp("pcontext_search", {"query": "cargo"}))
    with sqlite3.connect(home / "runtime/learning.sqlite") as db:
        raw = "\n".join(db.iterdump())
        assert all(
            v not in raw
            for v in [
                "NEVER_SAVE",
                "RAW_OUTPUT",
                "帮我检查",
                "真机测试",
                str(project_a),
            ]
        )
    ok(
        "workflow labels only, approval before reuse, scoped skills excluded from global MCP and links"
    )

    def codex_log(project, steps, *, complete=True, extra=None):
        sample = root / ".codex/sessions/local.jsonl"
        sample.parent.mkdir(exist_ok=True)
        lines = [{"type": "session_meta", "payload": {"cwd": str(project)}}]

        def event(name, **fields):
            return {"type": "event_msg", "payload": dict(type=name, **fields)}

        lines.append(event("task_started"))
        for command, exit_code in steps:
            lines.append(
                event(
                    "exec_command_end",
                    command=["/bin/zsh", "-lc", command],
                    exit_code=exit_code,
                    aggregated_output="RAW_OUTPUT",
                )
            )
        lines.append(event("task_complete" if complete else "turn_aborted"))
        if extra:
            lines.extend(
                [
                    {"type": "turn_context", "payload": {"cwd": str(extra)}},
                    {"role": "user", "content": quote},
                ]
            )
        sample.write_text("\n".join(map(json.dumps, lines)) + "\n")

    commands = [("cargo test", 0), ("cargo build --release", 0)]
    codex_log(project_a, commands)
    duplicate = run(*steps)
    assert duplicate["workflows_processed"] == 0 and not duplicate["candidates"]
    codex_log(project_b, commands, complete=False)
    assert not run(*steps, "--rescan")["workflows_processed"]
    codex_log(project_b, commands, extra=project_a)
    mixed = run(*steps, "--rescan", "--dry-run")
    assert not mixed["workflows_processed"]
    assert mixed["candidates"][0]["guidance"]["project"]["name"].startswith(
        "Unassigned"
    )
    codex_log(project_b, commands)
    other = run(*steps, "--rescan")["candidates"][0]
    run("inbox", "approve", other["id"])
    (idea,) = run("learning", "list")["shared"]
    assert idea["key"].startswith("skill:") and len(set(idea["projects"])) == 2
    promote = run("learning", "propose", idea["version"])["queued"]
    assert not run("learning", "list")["shared"]
    assert not fire(sid="before-share", cwd=root, prompt="打包流程")
    run("inbox", "dismiss", promote)
    assert not run("learning", "list")["shared"]
    assert not fire(sid="dismissed-share", cwd=root, prompt="打包流程")
    codex_log(project_b, [("npm test", 1), ("pnpm test", 0), ("cargo test", None)])
    recovery = run(*steps, "--rescan")["candidates"][0]
    assert recovery["source_quote"] == "failed npm test\nok pnpm test"
    assert recovery["body"] == "1. pnpm test" and not recovery.get("skill_name")
    ok(
        "workflow replay, ambiguous projects, aborted turns, separate sharing review and failed alternatives"
    )

    run(
        "methodology",
        "add",
        "--id",
        "long",
        "--title",
        "文档清单",
        "--body",
        "开始前核对预算。" * 500 + "结尾要求",
    )
    key = "methodology:long"
    run(
        "learning",
        "tune",
        key,
        "--trigger",
        "起草文档",
        "--except",
        "紧急通报",
        "--project-dir",
        str(project_a),
        "--cue",
        "准备材料",
    )
    (hit,) = run("recall", "--binding", "codex", "准备材料", cwd=project_a)
    assert "--detail" in hit["text"] and "结尾要求" not in hit["text"]
    read = ("recall", "--binding", "codex", "--detail", hit["version"])
    assert "结尾要求" in run(*read, cwd=project_a)["text"]
    run(*read, cwd=project_b, fail=True)
    run(*read, "--cwd", str(project_a), cwd=project_b, fail=True)
    run("learning", "tune", key, "--if-version", "old", "--paused", "true", fail=True)
    run("learning", "tune", key, "--if-version", hit["version"], "--paused", "true")
    run(*read, cwd=project_a, fail=True)
    run("learning", "tune", key, "--paused", "false", "--share-across-projects")
    assert run("recall", "--binding", "codex", "准备材料", cwd=project_b)
    ok("conditional CLI editing, revision guards, local full text and pause")

    tool(5, "cargo test", 0)
    tool(6, "cargo build --release", 0)
    fire("Stop", sid="workflow")
    run("attach", "codex", "--scenes", "coding", "--recall", "false")
    assert json.loads(path.read_text()) == base
    assert not fire(prompt="真机测试", sid="disabled")
    with sqlite3.connect(home / "runtime/learning.sqlite") as db:
        assert db.execute("SELECT count(*) FROM workflows").fetchone()[0] == 0
    run("detach", "codex")
    run("detach", "claude-code")
    assert (
        json.loads(cc_path.read_text()) == base and json.loads(path.read_text()) == base
    )
    path.write_text('{"hooks":{}}')
    run("attach", "codex", "--scenes", "coding", "--recall", "true")
    mcp_path = root / ".codex/config.toml"
    mcp_path.write_text('[mcp_servers.pcontext]\ncommand="other-profile"\n')
    run("detach", "codex")
    assert json.loads(path.read_text()) == {"hooks": {}}
    assert "other-profile" in mcp_path.read_text()
    ok("empty hook container restored even after a foreign MCP entry replaced ours")
    run("learning", "clear", fail=True)
    run("learning", "clear", "--confirm")
    assert not any(
        item["stats"]["shown"] for item in run("learning", "list")["lessons"]
    )
    ok("disable, queued-step purge, history cleanup and preservation of other hooks")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="pcontext user's example ") as tmp:
        test(Path(tmp).resolve())
    print(f"{len(passed)} learning scenarios passed")
