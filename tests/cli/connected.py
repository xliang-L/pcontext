"""Exercise the shipped CLI and three native request formats without provider accounts."""
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile

binary = Path(sys.argv[1]).resolve(strict=True)
fixture = Path(__file__).with_name("fixture_native.py")
quote = "发布前要验证备份可恢复，并指定复核人。"


def test(root):
    def install(file):
        file.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(fixture, file)
        file.chmod(0o700)

    for name in ("codex", "claude", "agy"):
        install(root/"bin"/name)
    home = root/"hub"
    env = dict(HOME=str(root), CFFIXED_USER_HOME=str(root), TMPDIR=str(root),
               PCONTEXT_HOME=str(home), PATH=f"{root}/bin:/usr/bin:/bin",
               PCONTEXT_BACKUP_PASSPHRASE="NEVER_LOG", PCONTEXT_VAULT_PASSPHRASE="NEVER_LOG",
               PCONTEXT_LLM_API_KEY="NEVER_LOG", FIXTURE_NATIVE_DIR=str(root))
    log = root/"calls.jsonl"

    def calls():
        return [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []

    def cli(*args, failure=False, mode="", data=""):
        (root/"mode").write_text(mode)
        p = subprocess.run([binary,"--json",*args], env=env, cwd=root, text=True,
                           input=data, capture_output=True, timeout=18)
        assert "NEVER_LOG" not in p.stderr+p.stdout
        assert bool(p.returncode) == failure, (args,p.stderr[:150],p.stdout[:80])
        return p.stderr if failure else json.loads(p.stdout or "{}")

    cli("init")
    cfg = (home/"pcontext.toml").read_bytes()
    for provider, cmd in [("codex","codex"),("claude-code","claude"),("antigravity","agy")]:
        before = len(calls())
        cli("distill","--via",provider,failure=True,data=quote)
        assert len(calls()) == before
        cli("attach",provider,"--scenes","coding")
        assert cli("distill","--via",provider,"--test")["reply"] == "OK"
        result = cli("distill","--via",provider,"--model","test-model",data=quote)
        assert [x["step"] for x in calls()[-3:]]==["test","extract","verify"]
        assert all(set(x["scenes"])=={"coding","core"} for x in calls()[-2:])
        assert all(x["tool"]==cmd and x["model"]=="test-model" for x in calls()[-2:])
        row=result["candidates"][0]
        assert row["source_quote"]==quote and row["source_model"]==provider+"/test-model"
        assert row["guidance"]["reviewed"]
        # The fixture proposed a scene-wide engineering rule without a project.
        assert row["guidance"]["project"]["name"]=="Unassigned / 待指定"
        assert cli("distill","--via",provider,mode="out-of-scope",data=quote)["rejected"]==1
        cli("distill","--via",provider,mode="broken",data=quote,failure=True)
        before=len(calls())
        cli("sync","--via",provider,"--offline",failure=True)
        cli("distill","--via",provider,"--provider",provider,failure=True,data=quote)
        cli("sync","--via",provider,"--from","claude-code,codex",failure=True)
        cli("distill","--via",provider,"--model=--verbose",failure=True,data=quote)
        assert len(calls())==before
        print("OK",provider,"mount required, scoped native input, two validated calls, no silent fallback")
    assert cli("inbox","list")==[] and (home/"pcontext.toml").read_bytes()==cfg
    for mode in ("multiple","incomplete"):
        cli("distill","--via","antigravity",mode=mode,failure=True,data=quote)
    blocked=cli("distill","--via","claude-code",mode="billing",failure=True,data=quote)
    assert "403" in blocked and "billing" in blocked
    print("OK incomplete and duplicate returns rejected, no credentials or raw provider logs")

    # Explicitly use another source and check that an unchanged failed session can be retried.
    folder=root/".codex/sessions"
    folder.mkdir(parents=True,exist_ok=True)
    for i in range(2):
        (folder/f"sample-{i}.jsonl").write_text(json.dumps({"role":"user","content":quote+str(i)}))
    run=("sync","--via","claude-code","--from","codex")
    n=len(calls())
    cli(*run,mode="billing",failure=True)
    assert len(calls())==n+1 and cli("inbox","list")==[]
    preview=cli(*run,"--dry-run")
    assert preview["sessions_scanned"]==2 and cli("inbox","list")==[]
    assert cli(*run,"--max-sessions","1","--dry-run")["sessions_scanned"]==1
    recovered=cli(*run)
    assert recovered["candidates_queued"]==2
    assert all(x["proposed_by"]=="distill:codex" and x["source_model"]=="claude-code" for x in recovered["candidates"])
    assert cli(*run)["sessions_scanned"]==0
    print("OK one selected source, separate executor, stop on access failure, retry and deduplicate")
    # Even a verbatim, durable-looking suggestion needs a separate future-use decision.
    (folder/"status.jsonl").write_text(json.dumps({"role":"user","content":"现在已经部署完成。"}))
    cli(*run,mode="missing-utility",failure=True)
    assert len(cli("inbox","list"))==2
    filtered=cli(*run,mode="not-useful")
    assert filtered["filtered"]==1 and filtered["candidates_queued"]==0
    assert cli(*run)["sessions_scanned"]==0
    assert cli(*run,"--rescan","--review","false",mode="not-useful")["filtered"]==3
    assert len(cli("inbox","list"))==2
    cli(*run,"--rescan","--max-sessions","1",mode="billing",failure=True)
    assert cli(*run,mode="not-useful")["sessions_scanned"]==1
    assert cli(*run)["sessions_scanned"]==0
    print("OK useful-only review, incomplete verdict retried, negative decisions checkpointed, single-pass parity")
    long_messages = ["以后汇报都写成三段。"] + ["进度正常。"] * 75 + ["撤回前面的三段要求。"] + ["进度正常。"] * 5
    (folder/"correction.jsonl").write_text("\n".join(json.dumps({"role":"user","content":s}) for s in long_messages))
    corrected=cli(*run,mode="later-correction")
    assert corrected["messages_sent"]==82 and corrected["message_batches"]==2
    assert corrected["filtered"]==1 and corrected["candidates_queued"]==0
    assert cli(*run)["sessions_scanned"]==0
    print("OK a withdrawal across the window boundary is visible to review, without accepting it as evidence")
    for i, line in enumerate(["每次交付都要注明适用平台。","这条原话不能被改写。"]):
        path=folder/f"retry-{i}.jsonl"
        path.write_text(json.dumps({"role":"user","content":line}))
        os.utime(path,(1700000000+i,1700000000+i))
    cli(*run,mode="invalid-newest",failure=True)
    assert cli(*run,mode="not-useful")["sessions_scanned"]==1
    assert any(c["source_quote"]=="每次交付都要注明适用平台。" for c in cli("inbox","list"))
    print("OK invalid evidence in a newer session does not starve the rest of the selected history")
    cli("detach","codex")
    n=len(calls())
    cli("distill","--via","codex",failure=True,data=quote)
    assert len(calls())==n
    # A deliberately independent provider remains available, even with no connection.
    assert cli("distill","--provider","codex","--test")["reply"]=="OK"
    print("OK detached mount cannot run and standalone CLI remains an explicit choice")

    cli("scene","delete","life-admin")
    custom = cli("scene","add","--name","旅行摄影","--description","出行拍摄计划与摄影偏好")
    cli("attach","codex","--scenes",custom["id"])
    photo_quote="每次出行拍摄前先检查存储卡和电池。"
    result=cli("distill","--via","codex",mode="custom-scene",data=photo_quote)
    assert result["candidates"][0]["scenes"]==[custom["id"]]
    assert all(x["scenes"]==[custom["id"]] for x in calls()[-2:])
    mismatch = cli("distill","--via","codex",mode="custom-scene-mismatch",data=photo_quote)
    assert mismatch["filtered"] == 1 and not mismatch["candidates"]
    cli("distill","--via","codex",mode="custom-scene-omitted",data=photo_quote,failure=True)
    assert cli("distill","--via","codex",mode="out-of-scope",data=photo_quote)["rejected"]==1
    print("OK custom scene name, scope and ID reach the mounted client, removed presets rejected")

    # The T3 install path is data, never an arbitrary program supplied by the user interface.
    os_id={"darwin":"darwin","linux":"linux"}.get(sys.platform)
    arch={"arm64":"arm64","aarch64":"arm64","x86_64":"x64"}.get(platform.machine())
    if not os_id or not arch or any((Path(d)/"agy").exists() for d in ("/usr/bin","/bin","/usr/local/bin","/opt/homebrew/bin")):
        return
    (root/"bin/agy").unlink()
    dest=root/".t3/tools/antigravity-acp"/f"{os_id}-{arch}"
    release="1"*64
    install(dest/"versions"/release/"antigravity")
    manifest=dest/"active.json"
    manifest.write_text(json.dumps({"releaseId":"../../../../bin"}))
    cli("distill","--via","ant","--test",failure=True)
    manifest.write_text(json.dumps({"releaseId":release}))
    assert cli("distill","--via","agy","--test")["reply"]=="OK"
    assert calls()[-1]["tool"]=="antigravity"
    print("OK active T3 Antigravity install detected, unsafe installation path refused")


if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="pc-connection-") as td:
        test(Path(td).resolve())
