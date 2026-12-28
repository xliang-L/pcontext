"""End-to-end personal memory tests. Disposable profiles, a fake model and real stdio MCP."""
import base64
import concurrent.futures
import contextlib
import http.cookiejar
import http.server
import threading
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import uuid

BIN=Path(sys.argv[1] if len(sys.argv)>1 else "target/debug/pcontext").resolve(strict=True)
ASSETS=Path(__file__).resolve().parents[2]/"crates/pcontext-cli/assets/album"
SCENE="life-admin"
ASK="ask-each-time"
TEXT="2025年4月7日，我和小林在大理看了日出。明年打算去瑞士。以后汇报先写结论。"


class Trial:
    def __init__(self, home, hub=None):
        self.home=Path(home)
        self.hub=hub or self.home/".pcontext"
        self.env=dict(HOME=str(home),CFFIXED_USER_HOME=str(home),PCONTEXT_HOME=str(self.hub),
                      TMPDIR=str(home),PATH=str(self.home/'bin')+':/usr/bin:/bin',
                      FIXTURE_NATIVE_DIR=str(home))
        self.client=urllib.request.build_opener(urllib.request.ProxyHandler({}),
            urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

    def cli(self,*args):
        return subprocess.run([BIN,*args],env=self.env,cwd=self.home,capture_output=True,check=True,text=True,timeout=30).stdout

    def attach(self,name,policy=ASK,scene=SCENE):
        self.cli("attach",name,"--scenes",scene,"--vault",policy)

    def __enter__(self):
        self.server=subprocess.Popen([BIN,"web","--no-open","--port","0"],cwd=self.home,env=self.env,
                                     stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
        try:
            link=next(row.split()[-1] for row in self.server.stdout if "/auth?ticket=" in row)
            assert link.startswith("http://127.0.0.1:")
            self.base=link.split("/auth?ticket=")[0]
            try:
                self.client.open(link,timeout=8).close()
            except urllib.error.HTTPError as err:
                # The debug CLI may have no browser bundle. The login still sets a cookie.
                if err.code not in (404,503):raise
            assert self.api("overview")["home"]==str(self.hub)
            return self
        except BaseException:
            self.__exit__(None,None,None)
            raise

    def __exit__(self,*exc):
        if self.server.poll() is None:
            self.server.terminate()
            self.server.wait(timeout=8)

    def api(self,path,body=None,expected=200,anonymous=False,method=None):
        opener=urllib.request.build_opener(urllib.request.ProxyHandler({})) if anonymous else self.client
        data=None if body is None else json.dumps(body).encode()
        req=urllib.request.Request(self.base+"/api/"+path,data=data,headers={"Content-Type":"application/json"},method=method)
        try:
            with opener.open(req,timeout=220) as res:
                assert expected==res.status,(path,expected,res.status)
                if res.headers.get_content_type().startswith("image/"):
                    assert "no-store" in res.headers["Cache-Control"]
                    return res.read()
                return json.load(res)
        except urllib.error.HTTPError as err:
            details=err.read().decode()[:230]
            assert err.code==expected,(path,err.code,expected,details)
            return details

    def mcp(self,tool=None,args=None,client="codex",fail=False):
        request=dict(jsonrpc="2.0",id=1,method="initialize",params={})
        if tool:request.update(method="tools/call",params=dict(name=tool,arguments=args or {}))
        res=subprocess.run([BIN,"mcp","--binding",client],env=self.env,cwd=self.home,text=True,timeout=102,
            input=json.dumps(request)+"\n",capture_output=True,check=True)
        reply=json.loads(res.stdout)["result"]
        if not tool:return reply["instructions"]
        assert bool(reply.get("isError"))==fail,(tool,reply)
        content=reply["content"][0]["text"]
        return content if fail else json.loads(content)

    def pending(self):
        for _ in range(120):
            pending=self.api("moments")["requests"]
            if pending:return pending[0]
            time.sleep(.055)
        raise AssertionError("No approval request")

    def inference(self, name="codex"):
        binding=next(x for x in self.api("overview")["bindings"] if x["harness"]==name)
        return dict(job_id=str(uuid.uuid4()),via=name,expected_model="",expected_binding_at=binding["last_projected_at"],
                    expected_endpoint="harness://"+name,expected_review=True,confirmed=True)


def ref(row):
    return {k:row[k] for k in ("id","revision")}

def ok(label):
    print("OK",label,flush=True)


def check_api_lock(t,vault_pass):
    """An already dispatched request may finish. A locked vault must stop the review request."""
    ready,go=threading.Event(),threading.Event()
    calls=[]
    class DelayedResponse(http.server.BaseHTTPRequestHandler):
        def log_message(self,*args):pass
        def do_POST(self):
            calls.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
            ready.set()
            go.wait(timeout=7)
            text=TEXT.split("。")[0]+"。"
            response=json.dumps(dict(moments=[dict(title="日出",place="大理",story=text,evidence=text)]))
            body=json.dumps(dict(choices=[dict(message=dict(content=response))])).encode()
            self.send_response(200)
            self.send_header("Content-Type","application/json")
            self.send_header("Content-Length",str(len(body)))
            self.end_headers()
            self.wfile.write(body)
    with http.server.ThreadingHTTPServer(("127.0.0.1",0),DelayedResponse) as service:
        threading.Thread(target=service.serve_forever,daemon=True).start()
        try:
            endpoint=f"http://127.0.0.1:{service.server_port}/v1"
            cfg=t.api("settings")["config"]["distill"]
            model=dict(cfg,provider="api",enabled=True,via_binding=False,semantic_review=True,
                base_url=endpoint,model="test-only",api_key_env="",auto_sync_interval_minutes=0)
            t.api("settings",dict(distill=model))
            with concurrent.futures.ThreadPoolExecutor() as pool:
                for step in ["stop","lock"]:
                    before=len(calls)
                    ready.clear()
                    go.clear()
                    token={"job_id":str(uuid.uuid4())}
                    data=dict(expected_endpoint=endpoint,expected_model="test-only",expected_review=True,confirmed=True,passage=TEXT,**token)
                    job=pool.submit(t.api,"moments/generate",data,400)
                    try:
                        assert ready.wait(timeout=7)
                        assert t.api("distill/status",token)["phase"]=="extracting"
                        if step=="stop":
                            assert t.api("distill/cancel",token)["cancelled"]
                        else:
                            t.api("vault/lock",{})
                            t.api("vault/unlock",dict(passphrase=vault_pass))
                    finally: go.set()
                    job.result(timeout=9)
                    assert len(calls)==before+1 and TEXT in calls[-1]["messages"][-1]["content"]
            t.api("settings",dict(distill=cfg))
        finally: service.shutdown()


def test(home):
    client=Trial(home)
    fake=home/'bin/codex'
    fake.parent.mkdir()
    shutil.copyfile(Path(__file__).with_name('fixture_moments.py'),fake)
    fake.chmod(0o700)
    for flags in (["--local-model","dev"],["--memories","--local-endpoint","http://127.0.0.1:8080/v1"],
                  ["--memories","--local-model","dev","--local-endpoint","https://example.invalid/v1"]):
        run=subprocess.run([BIN,"demo","--no-open",*flags],cwd=home,env=client.env,capture_output=True,timeout=8)
        assert run.returncode and b"/auth?ticket=" not in run.stdout
    client.cli('init')
    client.attach("codex")
    client.attach("claude-code","metadata-only")
    client.attach("antigravity",ASK,"coding")
    sample=(ASSETS/"coast.jpg").read_bytes()
    b64=base64.b64encode(sample).decode()
    vault_pass=str(uuid.uuid4())
    with client as t:
        api=t.api
        api("moments",expected=401,anonymous=True)
        api("moments",expected=423)
        api("vault/init",dict(passphrase=vault_pass))
        assert api("moments")["moments"]==[]
        body=dict(title="HIDDEN_DAY",kind="travel",place="HIDDEN_HARBOR",people="HIDDEN_FRIEND",
                  story="HIDDEN_PRIVATE_STORY",date="2025-04-07",tags=["HIDDEN_TAG"])
        create=dict(body=body,scene=SCENE,uploads=[b64])
        api("moments/write",{**create,"body":dict(body,date="2025-02-31")},400)
        api("moments/write",{**create,"uploads":[base64.b64encode(b'not a photo').decode()]},400)
        private=api("moments/write",create)["moment"]
        assert private['policy']=="deny" and len(private['photos'])==1
        photo="moments/"+private['id']+"/photo/"+private['photos'][0]
        api(photo,expected=401,anonymous=True)
        assert api(photo)==sample and api(photo+"?thumb=true")[:2]==b'\xff\xd8'
        public_body=dict(title="那次日出",kind="travel",place="大理",people="小林",story="那天我和小林一起等日出。",date="2025-04")
        shared=api("moments/write",dict(scene=SCENE,body=public_body,policy=ASK))["moment"]
        api("moments/write",dict(scene=SCENE,body=public_body,policy=ASK),409)
        api("moments/write",dict(**ref(shared),scene=SCENE,body=public_body,keep_photos=private['photos']),400)
        api("moments/remove",{"id":shared["id"],"revision":"old"},409)
        assert not api("inbox")["candidates"]
        assert not api("vault/items")["items"]
        assert t.mcp("pcontext_search",dict(query="HIDDEN_HARBOR")).get("results",[])==[]
        for path in (t.hub/"vault").glob("vault.enc.db*"):
            data=path.read_bytes()
            assert b'HIDDEN_' not in data and sample[200:360] not in data
        ok("encrypted text and photo, private default, valid dates, stale edit and cross-record photo checks")

        api("vault/items",dict(id="private-credential",kind="account",label="HIDDEN_LABEL",scenes=[SCENE],
                             fields={"HIDDEN_FIELD":"HIDDEN_VALUE"},policy=ASK))
        api("vault/items",dict(id="mine-only",kind="preference",label="HIDDEN_PREFERENCE",scenes=[SCENE],fields=dict(note="hidden"),policy="deny"))
        api("harnesses/reproject-all",{})
        instructions=(home/".codex/AGENTS.md").read_text()
        for value in [instructions,t.mcp()]:
            assert "accounts: 1" in value and "personal memories: 1" in value and "pcontext_moments_request" in value
            assert all(x not in value for x in ["HIDDEN_","private-credential","mine-only","大理","小林","那次日出","preferences:"])
        meta=t.mcp(client="claude-code")
        assert "accounts: 1" in meta and "pcontext_moments_request" not in meta and "pcontext_vault_request" not in meta
        assert not t.mcp(client="antigravity")
        assert not t.mcp("pcontext_scenes",client="antigravity")["private_assets"]["categories"]
        assert all(c["requestable"]==0 for c in t.mcp("pcontext_scenes",client="claude-code")["private_assets"]["categories"])
        assert b'HIDDEN_' not in json.dumps(t.mcp("pcontext_scenes")).encode()
        t.cli("attach","codex","--scenes",SCENE,"--vault",ASK,"--max-tokens","200")
        budget=api("overview")["binding_budgets"]["codex"]
        assert budget["used"]<=200
        compact=budget["short_asset_instructions"]
        assert "personal memories: 1" in compact and "accounts: 1" in compact and "HIDDEN_" not in compact
        assert compact in (home/".codex/AGENTS.md").read_text()
        t.cli("attach","codex","--scenes",SCENE,"--vault",ASK,"--max-tokens","2000")
        ok("real instruction files and MCP initialization list only authorized categories and counts, including small budgets")

        q=dict(scene=SCENE,query="大理",reason="HIDDEN_REQUEST_REASON")
        for tool in ["claude-code","antigravity"]:
            t.mcp("pcontext_moments_request",q,tool,fail=True)
        api("moments/agent/request",dict(q,harness="codex"),403,anonymous=True)
        t.mcp("pcontext_moments_propose",dict(scene=SCENE,title="第一次骑行",story="我第一次在大理骑了车。",place="大理"))
        pending=next(row for row in api("moments")["moments"] if row["pending"])
        assert pending["policy"]=="deny" and not api("inbox")["candidates"]
        assert "personal memories: 1" in t.mcp()
        with concurrent.futures.ThreadPoolExecutor() as pool:
            result=pool.submit(t.mcp,"pcontext_moments_request",q)
            req=t.pending()
            assert req["candidates"]==[shared['id']]
            api("moments/decide",dict(id=req["id"],selected=[ref(private)]),409)
            api("moments/decide",dict(id=req["id"],selected=[ref(shared)]),401,anonymous=True)
            api("moments/decide",dict(id=req["id"],selected=[ref(shared)]))
            approved=result.result(timeout=5)["memories"]
            assert len(approved)==1 and approved[0]["story"]==public_body["story"]
            assert set(approved[0])=={"title","date","place","people","story"}
            api("moments/decide",dict(id=req["id"],selected=[ref(shared)]),409)
            for action in ['decline','edit','lock','detach']:
                result=pool.submit(t.mcp,"pcontext_moments_request",q,fail=True)
                req=t.pending()
                before=ref(shared)
                if action=="lock":api("vault/lock",{})
                else:
                    if action=="edit":
                        shared=api("moments/write",dict(**before,scene=SCENE,body=public_body,policy=ASK))["moment"]
                    if action=="detach":t.cli("detach","codex")
                    api("moments/decide",dict(id=req['id'],selected=[] if action=="decline" else [before]))
                assert "大理" not in result.result(timeout=6)
                if action=="lock":
                    api("moments",expected=423)
                    api(photo,expected=423)
                    assert "personal memories: 1" in t.mcp()
                    api("vault/unlock",dict(passphrase=vault_pass))
                if action=="detach":t.attach("codex")
        assert "HIDDEN_" not in json.dumps(api("audit"))
        assert "Memory request invalidated" in json.dumps(api("audit"))
        ok("agent suggestions stay pending, single-use owner consent, decline, edit, lock and detach revoke access")

        api("settings",dict(auto_reproject=True))
        before={b["harness"]:b["last_projected_at"] for b in api("overview")["bindings"]}
        asset=dict(id="locked-image",label="HIDDEN_CAMERA",content_base64=b64,filename="test.jpg",scenes=[SCENE],policy="deny")
        api("vault/assets",asset)
        assert api("moments")["images"]==[{"id":"locked-image","label":"HIDDEN_CAMERA"}]
        copy=api("moments/write",dict(scene=SCENE,assets=["locked-image"],body=dict(title="HIDDEN_COPY")))["moment"]
        api("vault/items/locked-image",method="DELETE")
        assert api("moments/"+copy["id"]+"/photo/"+copy["photos"][0])==sample
        api("moments/remove",ref(copy))
        assert before=={b["harness"]:b["last_projected_at"] for b in api("overview")["bindings"]}
        asset["policy"]="metadata-only"
        api("vault/assets",asset)
        after={b["harness"]:b["last_projected_at"] for b in api("overview")["bindings"]}
        assert after["codex"]!=before["codex"] and after["antigravity"]==before["antigravity"]
        prompt=(home/".codex/AGENTS.md").read_text()
        assert "images: 1" in prompt and "HIDDEN_" not in prompt
        api("vault/items/locked-image",method="DELETE")
        assert "images: 1" not in (home/".codex/AGENTS.md").read_text()
        api("settings",dict(auto_reproject=False))
        ok("copy survives source deletion, private edits never rewrite instructions, shared counts update only for authorized scenes")

        sessions=home/".codex/sessions"
        sessions.mkdir(parents=True,exist_ok=True)
        (sessions/"example.jsonl").write_text('\n'.join(json.dumps(x) for x in
            [dict(role="user",content=TEXT),dict(role="assistant",content="HIDDEN_ASSISTANT"),dict(role="user",content="sk-"+"X"*32)]))
        picked=api("moments/passages",dict(harness="codex"))["sessions"]
        assert picked and picked[0]["messages"]==[TEXT],picked
        api("moments/generate",dict(t.inference(),passage=TEXT,confirmed=False),400)
        def gen(mode="",expected=200,**kw):
            (home/"mode").write_text(mode)
            return api("moments/generate",dict(t.inference(),**kw),expected)
        api("moments/passages",dict(harness="unknown"),409)
        # Metadata-only and unrelated scenes cannot be selected as a route for stored text.
        for name in ("claude-code","antigravity"):
            api("moments/generate",dict(t.inference(name),records=[ref(shared)]),403)
        api("moments/generate",dict(t.inference(),records=[ref(pending)]),409)
        assert not (home/"calls.jsonl").exists()
        for mode in ["bad_quote","rejected"]:
            out=gen(mode,passage=TEXT)
            assert not out["suggestions"] and out['rejected']==1
        gen("no_review",400,passage=TEXT)
        out=gen(passage=TEXT)
        assert len(out['suggestions'])==1
        candidate=out['suggestions'][0]
        assert candidate["origin"]["verified"] and candidate["origin"]["quote"] in TEXT
        assert len(api("moments")["moments"])==3
        write=dict(preview_id=out["preview_id"],index=0,scene=SCENE,body=candidate['body'])
        extracted=api("moments/write",write)["moment"]
        assert extracted["origin"]==candidate["origin"]
        api("moments/write",write,409)
        gen("wrong_reference",400,records=[ref(extracted)])
        gen("rejected",400,records=[ref(extracted)])
        review=gen(records=[ref(extracted),ref(shared)])
        summary=review['suggestions'][0]
        assert summary["origin"]["references"]==[extracted["id"],shared["id"]]
        assert '〔1〕' in summary['body']['story']
        saved=api("moments/write",dict(preview_id=review["preview_id"],index=0,scene=SCENE,body=summary["body"]))["moment"]
        assert saved["policy"]=="deny" and saved["body"]["kind"]=="recap"
        assert not api("inbox")["candidates"]
        ok("session selection excludes assistants and secrets, evidence and recap references validated, no implicit save")
        preview=gen(passage=TEXT)
        calls=home/"calls.jsonl"
        before=len(calls.read_text().splitlines())
        with concurrent.futures.ThreadPoolExecutor() as pool:
            (home/"mode").write_text("wait-verify")
            job=pool.submit(api,"moments/generate",dict(t.inference(),passage=TEXT),400)
            for _ in range(140):
                lines=calls.read_text().splitlines()
                if len(lines)>=before+2:break
                time.sleep(.045)
            assert len(lines)==before+2 and json.loads(lines[-1])["step"]=="verify"
            api("moments/generate",dict(t.inference(),passage=TEXT),409)
            api("vault/lock",{})
            job.result(timeout=6)
            try:
                os.kill(json.loads(lines[-1])["pid"],0)
                raise AssertionError("model client still running")
            except ProcessLookupError:pass
        api("vault/unlock",dict(passphrase=vault_pass))
        api("moments/write",dict(write,preview_id=preview["preview_id"]),409)
        assert len(api("moments")["moments"])==5
        check_api_lock(t,vault_pass)
        ok("scope and consent, simultaneous requests, lock cancels the CLI, drops previews and blocks a second API pass")
        backup=home/"archive.pctx.enc"
        key=str(uuid.uuid4())
        args=dict(path=str(backup),passphrase=key,include_vault=True)
        dest=home/"restored"
        for task in ("export","verify","restore"):
            report=api("backup",dict(args,action=task,destination=str(dest)))["report"]
            assert report["personal_memories"]==5 and report["memory_photos"]==1
        assert sample[500:800] not in backup.read_bytes()
        with Trial(home,dest) as restored:
            restored.api("vault/unlock",dict(passphrase=key))
            assert restored.api(photo)==sample
            assert len(restored.api("moments")["moments"])==5
            assert not restored.api("overview")["bindings"]
        api("moments/remove",ref(private))
        api(photo,expected=404)
        ok("encrypted backup, independent restore with original photo, no carried connections, deletion")

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix='pc-moments-') as root:
        test(Path(root).resolve())
