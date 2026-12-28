#!/usr/bin/env python3
"""Offline client for native memory extraction tests, never a real provider."""
import json
import os
import sys
import time
from pathlib import Path

root = Path(os.environ["FIXTURE_NATIVE_DIR"])
mode = (root / "mode").read_text().strip() if (root / "mode").is_file() else ""
args = sys.argv[1:]
assert args[0] == "exec" and args[-1] == "-"
assert not os.getenv("PCONTEXT_HOME") and os.getenv("PCONTEXT_INTERNAL_DISTILL") == "1"
assert "--ignore-user-config" in args and "--ephemeral" in args and "--no-subagents" in args
prompt = sys.stdin.read()
assert prompt.startswith("PCONTEXT_INTERNAL_DISTILL_V1\n")
source = json.loads(prompt.strip().splitlines()[-1])
assert all(word not in prompt for word in ("HIDDEN_", "data:image/", "life-", "NEVER_LOG", "photo_ids", "revision"))
schema = json.loads(Path(args[args.index("--output-schema")+1]).read_text())
keys = schema["properties"]
step = "verify" if "verdicts" in keys else "extract" if "moments" in keys else "recap"
with (root/"calls.jsonl").open("a") as log:
    print(json.dumps(dict(step=step,pid=os.getpid())),file=log)
if mode == "wait-" + step:
    time.sleep(40)
if step == "extract":
    assert list(source)==["passage"]
    s = source["passage"].split("。")[0] + "。"
    if mode == "bad_quote":
        s = "这段内容是模型杜撰的。"
    candidate=dict(title="在大理看日出",kind="travel",date="2025-04-07",place="大理",
                   story="我和小林在大理看了日出。",people="小林",tags=["旅行"],evidence=s)
    result=dict(moments=[candidate])
elif step == "verify":
    result=dict(verdicts=[dict(index=x["index"],keep=mode!="rejected") for x in source["proposals"]])
    if mode == "no_review":
        result["verdicts"]=[]
else:
    assert list(source)==["entries"]
    assert all(set(e)=={"number","title","date","place","people","sentences"} for e in source["entries"])
    result=dict(title="这段时间的足迹",sections=[dict(theme="去过的地方",highlights=[dict(number=x["number"],sentence=1) for x in source["entries"]])])
    if mode=="wrong_reference":
        result["sections"][0]["highlights"][0]["number"]=99
Path(args[args.index("--output-last-message")+1]).write_text(json.dumps(result))
