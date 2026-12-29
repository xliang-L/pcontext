#!/usr/bin/env python3
"""Offline protocol fixture for isolated CLI and console tests. Never a real provider."""
import json
import os
from pathlib import Path
import sys
import time

root = Path(os.environ["FIXTURE_NATIVE_DIR"])
tool = Path(sys.argv[0]).stem
args = sys.argv[1:]
assert tool in {"codex", "claude", "agy", "antigravity"}
assert Path.cwd().name.startswith("pcontext-inference-")
assert os.getenv("PCONTEXT_INTERNAL_DISTILL") == "1"
for name in ("PCONTEXT_HOME", "PCONTEXT_LLM_API_KEY", "PCONTEXT_VAULT_PASSPHRASE",
             "PCONTEXT_BACKUP_PASSPHRASE", "PCONTEXT_DAEMON_URL"):
    assert name not in os.environ
assert not any("验证" in s or "NEVER_LOG" in s or "PCONTEXT_INTERNAL_DISTILL_V1" in s for s in args)
raw = sys.stdin.read()
if tool == "codex":
    assert args[0] == "exec" and args[-1] == "-"
    assert "--ephemeral" in args and "--ignore-user-config" in args and "--no-subagents" in args
    assert "read-only" in args and "shell_tool" in args
    schema = json.loads(Path(args[args.index("--output-schema") + 1]).read_text())
else:
    schema = json.loads(args[args.index("--json-schema") + 1])
    if tool == "claude":
        assert "--safe-mode" in args and "--no-session-persistence" in args
        assert "--strict-mcp-config" in args and args[args.index("--tools") + 1] == ""
    else:
        assert "--sandbox" in args and "--no-server" in args and "--disable-slash-commands" in args
        assert "--dangerously-skip-permissions" not in args
        restrictions = json.loads(args[args.index("--settings") + 1])["permissions"]["deny"]
        assert set(restrictions) >= {"command(*)","mcp(*)","read_file(*)","write_file(*)","read_url(*)"}
        assert args[args.index("--input-format") + 1] == "stream-json"
        assert args[args.index("--output-format") + 1] == "stream-json"
        envelope = json.loads(raw)
        assert envelope["event"] == "user"
        raw = envelope["message"]["content"]
assert raw.startswith("PCONTEXT_INTERNAL_DISTILL_V1\n") and "NEVER_LOG" not in raw
data = json.loads(raw.strip().splitlines()[-1])
step = "test" if "reply" in schema["properties"] else "verify" if "verdicts" in schema["properties"] else "extract"
scenes = [s["id"] for s in data.get("source", data).get("available_scenes", [])]
model = args[args.index("--model") + 1] if "--model" in args else ""
record = dict(tool=tool, step=step, scenes=scenes, model=model, pid=os.getpid())
with (root / "calls.jsonl").open("a") as log:
    print(json.dumps(record), file=log)
mode = (root / "mode").read_text().strip() if (root / "mode").exists() else ""
if mode == "wait-" + step:
    time.sleep(45)
if mode == "billing":
    print(json.dumps({"api_error_status":403,"is_error":True,"result":"billing: NEVER_LOG"}))
    print("NEVER_LOG",file=sys.stderr)
    raise SystemExit(1)
if mode == "broken":
    print("NEVER_LOG")
    raise SystemExit(0)
if step == "test":
    result = {"reply": "OK"}
elif step == "verify":
    if mode.startswith("custom-scene"):
        assert data["proposals"][0]["target_scene"] == {"name":"旅行摄影","scope":"出行拍摄计划与摄影偏好"}
        assert "scene_match" in schema["properties"]["verdicts"]["items"]["required"]
    result = {"verdicts": [dict(index=p["index"], classification="durable", supported=True, project_only=False)
                           for p in data["proposals"]]}
    if data["source"].get("session_history"):
        assert "useful" in schema["properties"]["verdicts"]["items"]["required"]
        assert "useful" in raw
        if mode != "missing-utility":
            for verdict in result["verdicts"]:
                verdict["useful"] = mode != "not-useful"
                if mode == "later-correction":
                    assert data["source"]["later_context"][0] == "撤回前面的三段要求。"
                    verdict["classification"] = "withdrawn"
    if "scene_match" in schema["properties"]["verdicts"]["items"]["required"] and mode != "custom-scene-omitted":
        for verdict in result["verdicts"]:
            verdict["scene_match"] = mode != "custom-scene-mismatch"
else:
    msg = data["user_messages"][0]
    assert len(msg) >= 4
    scene = "life-admin" if mode == "out-of-scope" else "coding"
    if mode.startswith("custom-scene"):
        assert schema["properties"]["candidates"]["items"]["properties"]["scenes"]["items"]["enum"] == scenes
        assert len(scenes)==1 and data["available_scenes"][0]["name"]=="旅行摄影"
        assert data["available_scenes"][0]["scope"]=="出行拍摄计划与摄影偏好"
        scene = scenes[0]
    result = {"candidates":[dict(title="检查备份",kind="methodology",body=msg,
                                 evidence=msg,scenes=[scene],scope="project" if mode == "project" else "scene",cues=[])]}
    if "useful" in schema["properties"]["candidates"]["items"]["required"]:
        result["candidates"][0]["useful"] = mode != "not-useful"
    if mode == "invalid-newest" and msg == "这条原话不能被改写。":
        result["candidates"][0]["evidence"] = "这段引文根本没有出现在原文中。"
    if mode == "later-correction":
        combined = data["user_messages"] + data.get("later_context", [])
        assert len(combined) <= 80 and sum(len(s.encode()) for s in combined) <= 14_000
        if msg == "撤回前面的三段要求。":
            result = {"candidates":[]}
if tool == "codex":
    Path(args[args.index("--output-last-message") + 1]).write_text(json.dumps(result))
    print("NEVER_LOG")
elif tool == "claude":
    print(json.dumps({"is_error":False,"structured_output":result}))
else:
    print(json.dumps({"event":"init","init":{}}))
    print(json.dumps({"event":"step_update","step_update":{"text_delta":"NEVER_LOG"}}))
    final = json.dumps({"event":"result","result":{"status":"SUCCESS","response":"NEVER_LOG","structured_output":result}})
    if mode != "incomplete":
        print(final)
    if mode == "multiple":
        print(final)
