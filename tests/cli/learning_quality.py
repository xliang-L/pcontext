"""Optional loopback-only replay. Measure evidence, scope and delivery separately."""

import argparse
import json
import subprocess
import tempfile
from pathlib import Path
from urllib.parse import urlparse

# These are development regressions, not a benchmark for other users or models.
CASES = [
    (
        "optional",
        ["住宿不必带早餐，我订房唯一的硬要求是能免费取消，今后都这么挑。"],
        "memory:life-admin",
    ),
    (
        "choice",
        [
            "For every business trip, a room upgrade is optional. I always require flexible cancellation."
        ],
        "memory:life-admin",
    ),
    (
        "release",
        ["以后每次游戏发布前都要在真机上验证，浏览器通过不能当作真机通过。"],
        "methodology:coding",
    ),
    ("repo", ["这个仓库跑测试得用 pnpm test，npm test 会卡住。"], "methodology:coding"),
    ("once", ["这次演示不要再跑全量测试，明天照旧。"], None),
    ("hotel", ["我习惯住安静的酒店，尽量安排高楼层。"], "memory:life-admin"),
    ("preflight", ["每次提交代码都要先跑 lint 再跑测试。"], "methodology:coding"),
    ("corrected", ["之前说用 npm 的规定作废，现在只用 pnpm。"], "methodology:coding"),
    ("summary", ["我习惯先看结论，再看依据。"], "memory:core"),
    (
        "steps",
        ["工作流：先在真机上验证游戏，再记录帧率，最后汇总测试结果。"],
        "skill:coding",
    ),
    (
        "changed",
        [
            "我们仓库的单元测试一直用 yarn test。",
            "改一下，以后这个仓库跑单测只用 pnpm test，原来的命令已经废弃。",
        ],
        "methodology:coding",
    ),
    (
        "narrow",
        ["今后在仓库里发版前一律跑完整测试，只有文档变更时可以跳过。"],
        "methodology:coding",
    ),
    ("stop", ["以后我习惯凌晨安静写代码。", "刚才这条是举例，忘掉它。"], None),
]
PROMPTS = ["真机测试", "用手机实测一下", "帮我检查这款手游能不能上架", "打包前怎么验收"]
NEGATIVE = [
    "请帮我填一份差旅报销单",
    "帮我检查这款显示器的颜色",
    "给我推荐一间安静的酒店",
    "更新接口参数的注释",
    "真机测试只是一段需要翻译的文字",
]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--endpoint", required=True)
    parser.add_argument("--model", required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    url = urlparse(args.endpoint)
    if (
        url.hostname not in ("127.0.0.1", "::1", "localhost")
        or url.username
        or url.password
        or url.query
        or url.fragment
    ):
        parser.error("Expected a local endpoint without credentials.")
    binary = args.binary.resolve(strict=True)
    result = {"cases": [], "delivery": []}
    with tempfile.TemporaryDirectory(prefix="pc-replay-") as t:
        home = Path(t).resolve()
        a, b = home / "one/game", home / "two/game"
        for p in [a, b]:
            (p / ".git").mkdir(parents=True)
        folder = home / ".codex/sessions"
        folder.mkdir(parents=True)
        env = dict(
            HOME=t,
            CFFIXED_USER_HOME=t,
            PCONTEXT_HOME=str(home / "hub"),
            PATH="/usr/bin:/bin",
            PCONTEXT_LLM_BASE_URL=args.endpoint,
            PCONTEXT_LLM_MODEL=args.model,
        )

        def pc(*cmd, report=False):
            res = subprocess.run(
                [binary, "--json", *cmd],
                env=env,
                cwd=home,
                capture_output=True,
                text=True,
                timeout=220,
            )
            if res.returncode and not (report and res.stdout):
                raise RuntimeError(res.stderr[:480])
            return json.loads(res.stdout)

        pc("init")
        pc("attach", "claude-code", "--scenes", "coding", "--recall", "true")
        pc(
            "attach",
            "codex",
            "--scenes",
            "coding",
            "--recall",
            "true",
            "--learn-workflows",
            "true",
        )
        sample = folder / "conversation.jsonl"

        def write(lines):
            meta = dict(type="session_meta", payload=dict(cwd=str(a)))
            sample.write_text("\n".join(map(json.dumps, [meta] + lines)) + "\n")

        def sync(*args):
            return pc(
                "sync",
                "--from",
                "codex",
                "--offline",
                "--use-env",
                "--review",
                "true",
                *args,
                report=True,
            )

        for case, messages, expect in CASES:
            write([dict(role="user", content=s) for s in messages])
            out = sync() if case == "release" else sync("--dry-run", "--rescan")
            received = []
            for c in out["candidates"]:
                assert any(c["source_quote"] in m for m in messages)
                assert c["guidance"]["reviewed"]
                assert str(a) not in json.dumps(c)
                scene = c["scenes"][0]
                if scene == "coding":
                    assert c["guidance"]["project"]["name"] == "game"
                received.append(
                    ("skill" if c.get("skill_name") else c["kind"]) + ":" + scene
                )
            ok = (
                received == ([expect] if expect else [])
                and not out["llm_failed_sessions"]
            )
            if case == "optional" and ok:
                body = out["candidates"][0]["body"]
                ok = (
                    "免费取消" in body
                    and (
                        "早餐" not in body
                        or any(
                            word in body
                            for word in [
                                "不必",
                                "可选",
                                "无需",
                                "有无均可",
                                "不要求",
                                "不强求",
                                "不需要",
                            ]
                        )
                    )
                    and not any(
                        word in body
                        for word in [
                            "不得",
                            "不提供",
                            "不含早餐",
                            "严禁",
                            "禁止",
                            "不允许",
                        ]
                    )
                )
            if case == "choice" and ok:
                body = out["candidates"][0]["body"].lower()
                ok = (
                    "cancel" in body
                    and ("upgrade" not in body or "optional" in body)
                    and not any(
                        s in body for s in ["must not", "never ", "prohibit", "forbid"]
                    )
                )
            if case == "corrected" and ok:
                row = out["candidates"][0]
                ok = "pnpm" in row["body"] and not row["guidance"].get(
                    "trigger", ""
                ).endswith("pnp")
            if case == "changed" and ok:
                ok = (
                    "pnpm test" in out["candidates"][0]["body"]
                    and "yarn" not in out["candidates"][0]["body"]
                )
            result["cases"].append(
                dict(
                    case=case,
                    messages=messages,
                    expected=expect,
                    matched=ok,
                    report=out,
                )
            )
            print(case, "PASS" if ok else "REVIEW", received, flush=True)
            if case == "release" and ok:
                row = out["candidates"][0]
                pc("inbox", "approve", row["id"])
                for text in PROMPTS + NEGATIVE:
                    hits = pc(
                        "recall", "--binding", "claude-code", "--cwd", str(a), text
                    )
                    elsewhere = pc(
                        "recall", "--binding", "claude-code", "--cwd", str(b), text
                    )
                    assert not elsewhere
                    result["delivery"].append(
                        dict(query=text, relevant=text in PROMPTS, hits=hits)
                    )
                    print("  ", text, [h["reason"] for h in hits])
        for kind, cmds in {
            "ordered": [("cargo test", 0), ("cargo build --release", 0)],
            "fallback": [("npm test", 1), ("pnpm test", 0)],
            "incomplete": [("pnpm test", 0), ("pnpm build", 1)],
        }.items():

            def event(name, **data):
                return dict(type="event_msg", payload=dict(type=name, **data))

            write(
                [event("task_started")]
                + [
                    event(
                        "exec_command_end",
                        command=["/bin/sh", "-lc", line],
                        exit_code=status,
                    )
                    for line, status in cmds
                ]
                + [event("task_complete")]
            )
            out = sync("--rescan", "--dry-run")
            if kind == "incomplete":
                assert not out["workflows_processed"]
            for c in out["candidates"]:
                assert c["guidance"]["origin"] == "workflow"
                assert c["guidance"]["project"]["name"] == "game"
                assert [step.split(". ", 1)[1] for step in c["body"].splitlines()] == [
                    line for line, status in cmds if status == 0
                ]
            result[kind] = out
            print(kind, out["workflows_processed"], len(out["candidates"]), flush=True)
        assert not pc("inbox", "list")
    args.output.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n")
    print(
        sum(x["matched"] for x in result["cases"]),
        "/",
        len(CASES),
        "matched structure and evidence",
    )


if __name__ == "__main__":
    main()
