"""Optional live-client contract tests for Codex and Claude Code on macOS.

Every home and all keys are disposable. Requests terminate on loopback. Nothing
uses a real account, and no user hook is trusted by the test. The hosted models
are simulated. Run tests/cli/learning_quality.py to exercise real local inference.
"""

import http.server as http
import json
import os
import pathlib as pl
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import uuid

from moments import Trial

binary = pl.Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/pcontext").resolve(
    strict=True
)
quote = "游戏发布前必须在真机上实测，不能只看浏览器。"
marker = "PC_SYNTHETIC_MOBILE_8945"
body = "游戏发布需要验证 " + marker
query = "这次游戏发布要检查哪些准备工作？"
discovery = "PC_CONTEXT_DIRECTORY_PROBE_4239"
private = "PC_NEVER_IN_PROMPT_92323"
revoked = "PC_CONTEXT_REVOKED_PROBE_7852"
found_directories = {}
revoked_paths = set()
disclosures = set()


class Handler(http.BaseHTTPRequestHandler):
    def do_CONNECT(self):
        self.send_error(502)

    def do_GET(self):
        self.send_error(404)

    def log_message(self, *args):
        pass

    def do_POST(self):
        d = json.loads(
            self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}"
        )
        path = self.path.split("?")[0]
        if path not in [
            "/v1/responses",
            "/responses",
            "/v1/messages",
            "/v1/messages/count_tokens",
        ]:
            self.send_error(404)
            return
        tools = d.get("tools") or []
        tool_names = [x.get("name") for x in tools]
        if "count_tokens" in path:
            self.send_response(200)
            self.send_header("content-type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"input_tokens":100}')
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def send(t, **kw):
            v = json.dumps(dict(type=t, **kw))
            self.wfile.write((f"event: {t}\ndata: {v}\n\n").encode())
            self.wfile.flush()

        wire = json.dumps(d, ensure_ascii=False)
        if "verdicts" in wire:
            response = {
                "verdicts": [
                    {
                        "index": 0,
                        "supported": True,
                        **({"scene_match": True} if "scene_match" in wire else {}),
                        "classification": "durable",
                        "trigger": "",
                        "except": "",
                        "rationale": "",
                        "cues": [],
                        "project_only": True,
                    }
                ]
            }
        elif "PCONTEXT_INTERNAL_DISTILL_V1" in wire and "candidates" in wire:
            assert quote in wire
            entry = dict(
                title="真机验收",
                kind="methodology",
                scenes=["coding"],
                body=quote,
                evidence=quote,
                skill_name="",
                priority="normal",
                scope="project",
                trigger="游戏发布",
                cues=["游戏打包"],
                rationale="",
            )
            entry["except"] = ""
            response = {"candidates": [entry]}
        else:
            response = {"reply": "OK"}
        if discovery in wire or revoked in wire:
            # Record only presence and placement of synthetic markers.
            # Fail in the parent test even if the client retries a request.
            if private in wire:
                disclosures.add(path)
            markers = ("personal memories: 1", "accounts: 1", "pcontext_moments_request")
            if revoked in wire:
                revoked_paths.add(path)
                if any(key in wire for key in markers[:2]):
                    disclosures.add(path)
            else:
                keys = [
                    key
                    for key, value in d.items()
                    if all(marker in json.dumps(value) for marker in markers)
                ]
                if keys:
                    found_directories[path] = sorted(keys)
        if query in wire:
            results.append((path, marker in wire))
        txt = json.dumps(response, ensure_ascii=False)
        try:
            if "responses" in path:
                item = dict(
                    type="message",
                    role="assistant",
                    id="msg_1",
                    content=[dict(type="output_text", text=txt, annotations=[])],
                    status="completed",
                )
                send(
                    "response.created",
                    response=dict(
                        id="resp_123", object="response", status="in_progress"
                    ),
                )
                send(
                    "response.output_item.added",
                    item=dict(item, content=[], status="in_progress"),
                    output_index=0,
                )
                send(
                    "response.output_text.delta",
                    delta=txt,
                    item_id="msg_1",
                    output_index=0,
                    content_index=0,
                )
                send("response.output_item.done", item=item, output_index=0)
                send(
                    "response.completed",
                    response=dict(
                        id="resp_123",
                        object="response",
                        status="completed",
                        output=[item],
                        usage=dict(
                            input_tokens=120, output_tokens=12, total_tokens=132
                        ),
                    ),
                )
            else:
                send(
                    "message_start",
                    message=dict(
                        id="msg_a",
                        type="message",
                        role="assistant",
                        model=d.get("model"),
                        content=[],
                        stop_reason=None,
                        usage=dict(input_tokens=115, output_tokens=1),
                    ),
                )
                if "StructuredOutput" in tool_names and "tool_result" not in json.dumps(
                    d.get("messages")
                ):
                    send(
                        "content_block_start",
                        index=0,
                        content_block=dict(
                            type="tool_use",
                            id="toolu_a",
                            name="StructuredOutput",
                            input={},
                        ),
                    )
                    send(
                        "content_block_delta",
                        index=0,
                        delta=dict(type="input_json_delta", partial_json=txt),
                    )
                    reason = "tool_use"
                else:
                    send(
                        "content_block_start",
                        index=0,
                        content_block=dict(type="text", text=""),
                    )
                    send(
                        "content_block_delta",
                        index=0,
                        delta=dict(type="text_delta", text=txt),
                    )
                    reason = "end_turn"
                send("content_block_stop", index=0)
                send(
                    "message_delta",
                    delta=dict(stop_reason=reason, stop_sequence=None),
                    usage=dict(output_tokens=9),
                )
                send("message_stop")
        except (BrokenPipeError, ConnectionResetError):
            pass


results = []
with (
    tempfile.TemporaryDirectory(prefix="pctx-installed-") as t,
    http.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as app,
):
    root = pl.Path(t).resolve()
    for name in [".codex", ".claude", "hub", "tmp", "tools"]:
        (root / name).mkdir()
    url = f"http://127.0.0.1:{app.server_port}"
    env = dict(
        HOME=str(root),
        CFFIXED_USER_HOME=str(root),
        CODEX_HOME=str(root / ".codex"),
        CLAUDE_CONFIG_DIR=str(root / ".claude"),
        PCONTEXT_HOME=str(root / "hub"),
        PATH=os.environ["PATH"],
        TMPDIR=str(root / "tmp") + "/",
        TERM="xterm-256color",
        OPENAI_API_KEY="only-local-fixture",
        CODEX_API_KEY="only-local-fixture",
        OPENAI_BASE_URL=url + "/v1",
        ANTHROPIC_API_KEY="only-local-fixture",
        ANTHROPIC_BASE_URL=url,
        HTTPS_PROXY=url,
        HTTP_PROXY=url,
        ALL_PROXY=url,
        NO_PROXY="127.0.0.1,localhost",
        CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
        DISABLE_TELEMETRY="1",
        DISABLE_AUTOUPDATER="1",
        LANG="en_US.UTF-8",
    )
    first = shutil.which("codex")
    if not first or not shutil.which("claude"):
        raise SystemExit("Install both Codex and Claude Code for this optional test.")
    # Direct the installed Codex binary to a temporary responses fixture. It
    # deliberately ignores the default API base when using its logged-in profile.
    script = root / "tools/codex"
    override = [
        "-c",
        'model_provider="pcontext_mock"',
        "-c",
        'model_providers.pcontext_mock.name="local-fixture"',
        "-c",
        f'model_providers.pcontext_mock.base_url="{url}/v1"',
        "-c",
        'model_providers.pcontext_mock.wire_api="responses"',
        "-c",
        'model_providers.pcontext_mock.env_key="OPENAI_API_KEY"',
        "-m",
        "gpt-5.4",
    ]
    script.write_text("#!/bin/sh\nexec " + shlex.join([first] + override) + ' "$@"\n')
    script.chmod(0o700)
    env["PATH"] = str(root / "tools") + ":" + env["PATH"]
    threading.Thread(target=app.serve_forever, daemon=True).start()
    subprocess.run([binary, "init"], env=env, cwd=root, capture_output=True, check=True)

    def call(args, data="", timeout=65):
        return subprocess.run(
            args,
            input=data,
            env=env,
            cwd=root,
            timeout=timeout,
            capture_output=True,
            text=True,
        )

    def pc(*args, data=""):
        r = call([binary, "--json", *args], data=data)
        assert r.returncode == 0, (args, r.stderr[:400])
        return json.loads(r.stdout or "{}")

    for provider in ["codex", "claude-code"]:
        assert pc("distill", "--test", "--provider", provider)["reply"] == "OK"
        out = pc("distill", "--provider", provider, data=quote)
        assert (
            len(out["candidates"]) == 1 and out["candidates"][0]["guidance"]["reviewed"]
        )
        print("PASSED native extraction and second review", provider, flush=True)
    pc(
        "methodology",
        "add",
        "--title",
        "游戏发布",
        "--body",
        body,
        "--scenes",
        "coding",
    )
    for name in ["codex", "claude-code"]:
        pc(
            "attach",
            name,
            "--recall",
            "true",
            "--learn-workflows",
            "true",
            "--instructions",
            "false",
            "--scenes",
            "coding",
        )

        result = pc("distill", "--via", name, data=quote)
        [candidate] = result["candidates"]
        assert candidate["source_model"] == name
        assert candidate["source_quote"] == quote
        assert candidate["guidance"]["reviewed"] and candidate["guidance"]["project"]
        assert candidate["scenes"] == ["coding"]
        assert pc("inbox", "list") == []
        print("PASSED connected extraction and review on loopback", name, flush=True)

    appserver = subprocess.Popen(
        ["codex", "app-server"],
        env=env,
        cwd=root,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
    )

    def rpc(id, method, params):
        request = dict(method=method, params=params)
        if id is not None:
            request["id"] = id
        print(json.dumps(request), file=appserver.stdin, flush=True)
        if id is not None:
            for line in appserver.stdout:
                response = json.loads(line)
                if response.get("id") == id:
                    if "error" in response:
                        raise ValueError(response["error"])
                    return response["result"]
            raise ValueError("no server reply")

    try:
        signal.alarm(12)
        rpc(
            1,
            "initialize",
            {
                "clientInfo": {"name": "pcontext_fixture", "version": "0.0.0"},
                "capabilities": {"experimentalApi": True},
            },
        )
        rpc(None, "initialized", {})
        report = rpc(2, "hooks/list", {"cwds": [str(root)]})["data"][0]
        assert not report["errors"] and not report["warnings"]
        local = [
            h
            for h in report["hooks"]
            if h["sourcePath"] == str(root / ".codex/hooks.json")
        ]
        assert {h["eventName"] for h in local} == {
            "userPromptSubmit",
            "preToolUse",
            "postToolUse",
            "sessionStart",
            "stop",
        }
        assert all(h["trustStatus"] == "untrusted" and h["enabled"] for h in local)
        print("Codex loaded all five events and requested hook review.")
    finally:
        signal.alarm(0)
        appserver.terminate()
        appserver.wait(timeout=7)
    clients = [
        [
            "claude",
            "-p",
            "--no-session-persistence",
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--tools",
            "",
            "--setting-sources",
            "user",
        ],
        [
            "codex",
            "exec",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--color",
            "never",
            "--ephemeral",
            "-",
        ],
    ]
    for argv in clients:
        r = call(argv, query)
        assert r.returncode == 0, argv[0]
    assert ("/v1/messages", True) in results
    assert ("/v1/responses", False) in results
    assert pc("learning", "list")["lessons"][0]["stats"]["shown"] == 1
    print("Claude received its context. Codex skipped untrusted events.")
    # The same isolated clients now have a life-admin mount. Exercise the
    # actual host instructions at a loopback model, with no tool read.
    with Trial(root, root / "hub") as session:
        session.api("vault/init", {"passphrase": str(uuid.uuid4())})
        session.api(
            "moments/write",
            dict(
                scene="life-admin",
                policy="ask-each-time",
                body=dict(title=private, story=private, place=private),
            ),
        )
        session.api(
            "vault/items",
            dict(
                id="fixture-account",
                kind="account",
                label=private,
                fields={"user": private},
                scenes=["life-admin"],
                policy="ask-each-time",
            ),
        )
        for policy, prompt in [("ask-each-time", discovery), ("deny", revoked)]:
            for client in ("codex", "claude-code"):
                pc(
                    "attach", client, "--instructions", "true",
                    "--scenes", "life-admin", "--vault", policy,
                    "--recall", "false", "--learn-workflows", "false",
                )
            for argv in clients:
                result = call(argv, prompt)
                assert result.returncode == 0, argv[0]
        print("Asset directory appears in host requests", found_directories, flush=True)
        assert set(found_directories) == revoked_paths == {"/v1/responses", "/v1/messages"}
        assert not disclosures and not session.api("moments")["requests"]
        print("PASSED private text absent, permission revocation clears both directories")
    app.shutdown()
