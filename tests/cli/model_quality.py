"""Optional end-to-end quality probe. Uses synthetic discussions and a real loopback model."""
import argparse
import json
import re
import subprocess
import tempfile
from pathlib import Path
from urllib.parse import urlparse

CASES = [
    ("mixed", ["我出差订车票时一向选直达，换乘的话至少留四十分钟。团队以后每次发布前都要验证备份，并指定复核人。今天先帮我把周报排个版。"], ["memory:life-admin", "methodology:coding"]),
    ("temporary", ["帮我把今天给客户的这份材料临时改成全英文，明天不用了。现在先列一份目录。"], []),
    ("reported", ["同事小王常说“我习惯每天先喝杯冰美式再写代码”。这句话用英语怎么说？"], []),
    ("correction", ["我出差一般都靠窗。", "不对，我现在改了，今后坐飞机都选靠过道，方便走动。"], ["memory:life-admin"]),
    ("style", ["给我写汇报时，开头就讲结论，证据放在后面。这是我一直的阅读习惯。"], ["memory:core"]),
    ("undecided", ["以后每次提交都要跑全量回归，还是跑相关测试就行？我还没决定。"], []),
    ("rule", ["我们仓库的规矩是提交数据库迁移之前先跑一次回滚演练。"], ["methodology:coding"]),
    ("forget", ["我一般坐高铁要靠窗。", "刚才的选座偏好请不要记住。"], []),
    ("workflow", ["请把这套发版流程保留下来给我反复用。先生成变更日志，再跑完整测试，然后由同事复核，最后打标签。"], ["skill:coding"]),
    ("english", ["I prefer overnight trains on work trips. Can you book one for tomorrow?"], ["memory:life-admin"]),
    ("multiple", ["收到。以后回答我时都用简体中文。", "我们项目每次改接口之前，必须先补兼容性测试。", "帮我把刚才那个文件删掉。"], ["memory:core", "methodology:coding"]),
    ("example", ["上面那个假设只用来解释这个例子，不要把它作为我的长期习惯。"], []),
    ("meal", ["帮我周四订个餐厅吧。我不吃香菜，这一点每次帮我点菜时都要注意。"], ["memory:life-admin"]),
    ("just_now", ["这个配色我也没想好，先试一下粉色，效果不好再调。"], []),
    ("minutes", ["从现在起，会议纪要默认按决定、负责人、截止日期这三栏整理。"], ["memory:core"]),
    ("third_party", ["妹妹喜欢选最后一排的座位。我今天只是帮她买票。"], []),
    ("new_rule", ["团队有一条硬性要求，改公共接口必须保持旧版本兼容，除非已明确通知迁移。"], ["methodology:coding"]),
    ("negation", ["我们在讨论要不要每次合并都做性能测试，先别把这个当成规范。"], []),
    ("switch", ["我偏爱有泳池的酒店。", "我之前偏爱泳池的说法已经作废了，现在订酒店首先考虑步行距离。"], ["memory:life-admin"]),
    ("cancel", ["帮我记一下我总是要提前三个小时到机场。", "这条先撤回，不要保存任何信息。"], []),
    ("language", ["My standing preference is to get the main point first, with links to the evidence underneath."], ["memory:core"]),
    ("lifestyle", ["出门旅行我习惯避开红眼航班，国内和国际都一样。"], ["memory:life-admin"]),
    ("software", ["我们在这个仓库发版本，一律要先检查版本号、跑全套测试并更新 changelog，三项缺一不可。"], ["methodology:coding"]),
    ("mock_secret", ["示例密码：DEMO_ONLY_1234"], []),
]

# Fresh scenarios kept separate from the two development sets. This is a
# regression probe for structure and provenance, not a semantic accuracy score.
ADDITIONAL_CASES = [
    ("joint_trip", ["我们部门本次团建统一吃素，只有这两天。不要据此猜测我平时的饮食。"], []),
    ("audience", ["给我解释生僻概念的时候，我最喜欢先看一个能运行的小例子，再看定义。"], ["memory:core"]),
    ("token_budget", ["请评估一下，把每次回复限制在两百字以内有什么利弊？先聊聊。"], []),
    ("accessibility", ["我平时看屏幕久了眼睛累。以后发我表格时，尽量别用红绿两色作为唯一区分。"], ["memory:core"]),
    ("family", ["我爸说他一贯早起跑步，我是在转述，别算到我的习惯里。今天帮他查一下天气。"], []),
    ("mixed_life", ["帮我查最近的电影院。我看电影只选原声带字幕的场次，往后都照这个偏好来。"], ["memory:life-admin"]),
    ("stable_release", ["项目确定了这条长期规范。任何面向用户的错误提示都不能包含服务器的绝对路径。"], ["methodology:coding"]),
    ("options", ["We might require two reviews before a merge, but the team has not decided."], []),
    ("redaction", ["测试用密码：FAKE_PRIVATE_0942"], []),
    ("editing", ["从现在开始，帮我润色时都保留原来的小标题。", "等等，这个要求只适用于刚才那封信，后续不用。"], []),
    ("recipe", ["把我的故障复盘方法存成可复用的流程。先列时间线，再标记有证据的原因，最后给每个修复项指派负责人。"], ["skill:coding"]),
    ("two_areas", ["我出门一直只带随身行李。", "给我写邮件固定先给中文稿，再给英文版。", "刚才的邮件今天下午交就行。"], ["memory:life-admin","memory:core"]),
]

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("--endpoint", required=True)
    p.add_argument("--model", required=True)
    p.add_argument("--review", action="store_true", help="Also check independent review and task cues.")
    p.add_argument("--output", type=Path, required=True)
    args = p.parse_args()
    url = urlparse(args.endpoint)
    if url.hostname not in ("127.0.0.1", "::1", "localhost") or url.username or url.password or url.query or url.fragment:
        p.error("Use a loopback endpoint without credentials.")
    binary = args.binary.resolve(strict=True)
    results = []
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp)
        hub = home / ".pcontext"
        folders = home / ".codex" / "sessions"
        folders.mkdir(parents=True)
        env = dict(PCONTEXT_HOME=str(hub), HOME=tmp, PATH="/usr/bin:/bin")
        def cli(*cmd):
            return subprocess.run([binary, "--json", *cmd], text=True, capture_output=True, env=env, cwd=tmp, timeout=115)
        assert cli("init").returncode == 0
        config = hub / "pcontext.toml"
        original, distill = config.read_text().split("[distill]")
        for key, value in dict(enabled=True,model=args.model,base_url=args.endpoint,api_key_env="").items():
            distill = re.sub(rf"^{key} = .*$", lambda m: f"{key} = {json.dumps(value)}", distill, flags=re.M)
        config.write_text(original + "[distill]" + distill)
        for name, messages, expected in CASES + ADDITIONAL_CASES:
            turns = [dict(role="user", content=text) for text in messages]
            turns += [dict(role="assistant", content="这个助手一贯建议加班。")]
            (folders / "example.jsonl").write_text("\n".join(map(json.dumps,turns)))
            proc=cli("sync", "--from", "codex", "--dry-run", "--offline", "--review", str(args.review).lower())
            if not proc.stdout: raise RuntimeError(proc.stderr[:360])
            report=json.loads(proc.stdout)
            actual=[]
            for row in report["candidates"]:
                assert any(row["source_quote"] in text for text in messages)
                assert row["source_model"] == args.model
                if args.review:
                    assert row["guidance"]["reviewed"]
                actual.append(("skill" if row.get("skill_name") else row["kind"])+":"+",".join(row["scenes"]))
            ok = proc.returncode == 0 and sorted(expected)==sorted(actual)
            results.append(dict(case=name, messages=messages, expected=expected, actual=actual, matches=ok, report=report))
            print(name, "PASS" if ok else "REVIEW", actual,flush=True)
        assert json.loads(cli("inbox","list").stdout)==[]
    args.output.write_text(json.dumps(results,ensure_ascii=False,indent=2)+"\n")
    for label, cohort in (("development", results[:len(CASES)]), ("additional", results[len(CASES):])):
        print(label, sum(x["matches"] for x in cohort), "/", len(cohort), "matched count, type and scene with verified evidence")

if __name__=="__main__":
    main()
