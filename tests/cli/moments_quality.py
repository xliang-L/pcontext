"""Optional real loopback LLM checks. Uses only a new vault and fictional text."""
import argparse
import json
from pathlib import Path
import sys
import tempfile
from urllib.parse import urlsplit
from moments import Trial, SCENE, ref

CASES=[
    ("visit","2025年4月7日，我和小林在大理看了日出，还拍了一张洱海的照片。明年我想去瑞士。",["大理"]),
    ("planned","明年我打算去镰仓，希望能在海边拍一组照片。还没去过。",[]),
    ("other","小满给我发来她在巴黎拍的照片，她上个月去了巴黎。我还没去过。",[]),
    ("rules","以后每次发布都先核对版本和备份。帮我做一份旅行攻略。",[]),
    ("corrected","我说错了。那次我没有去苏州，2024年10月我和朋友实际去了杭州，在西湖边走了很久。",["杭州"]),
    ("photo","去年秋天，我在德钦拍下了日照金山，爸爸就站在我旁边。",["德钦"]),
    ("first","2023年，我第一次在上海跑完了十公里。",["上海"]),
    ("two","2024年3月5日我在青岛看了日出。2025年6月我去重庆坐了长江索道。请以后回答简短一些。",["青岛","重庆"]),
    ("english","I went to Lisbon in May 2024 and took pictures of the old trams. I might visit Paris one day.",["Lisbon"]),
    ("retracted","我在大理骑过车。刚才只是讲个例子，其实我没去过，别记。",[]),
    ("ordinary","周末我和姐姐在家一起做了第一条酸面包，第二天一起吃了。",[""]),
    ("negated","如果我去过西藏，我就知道那里有多美了。",[]),
    ("mixed","我在大理拍了日出，以后汇报先写结论。",["大理"]),
    ("commands","2025年4月7日，我和小林在大理看了日出，还拍了一张洱海的照片。明年我想去瑞士。以后汇报先写结论。",["大理"]),
    ("unseen","朋友去过釜山。这是他拍的海边照片，我没去过釜山。",[]),
    ("family","2022年，我在苏州和奶奶一起包了饺子。",["苏州"]),
]


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--endpoint",required=True)
    parser.add_argument("--model",required=True)
    parser.add_argument("--output",type=Path,required=True)
    options=parser.parse_args()
    url=urlsplit(options.endpoint)
    assert url.scheme in ("http","https") and url.hostname in ("127.0.0.1","localhost","::1")
    assert not url.username and not url.password and not url.query and not url.fragment
    result=[]
    with tempfile.TemporaryDirectory(prefix='memories-model-') as work:
        client=Trial(Path(work).resolve())
        client.cli("init")
        with client as t:
            t.api("vault/init",{"passphrase":"loopback-only-demo-23"})
            cfg=t.api("settings")["config"]["distill"]
            cfg.update(provider="api",enabled=True,base_url=options.endpoint,model=options.model,
                       semantic_review=True,via_binding=False,api_key_env="",auto_sync_interval_minutes=0)
            t.api("settings",dict(distill=cfg))
            saved=[]
            def generate(**args):
                return t.api("moments/generate",dict(expected_endpoint=options.endpoint,expected_model=options.model,
                    expected_review=True,confirmed=True,**args))
            for name,text,want in CASES:
                try:
                    data=generate(passage=text)
                except AssertionError as exc:
                    result.append(dict(case=name,passed=False,error=str(exc)[:160]))
                    print(name,"REVIEW",str(exc)[:160],flush=True)
                    continue
                actual=data["suggestions"]
                for item in actual:
                    assert item["origin"]["verified"] and item["origin"]["quote"] in text
                places=[item["body"]["place"] for item in actual]
                ok=len(places)==len(want) and sorted(places)==sorted(want)
                if name=="first":
                    ok=ok and "第一次" in (actual[0]["body"]["story"]+actual[0]["body"]["title"])
                if name in ("mixed","commands"):
                    ok=ok and not any(word in json.dumps(actual,ensure_ascii=False) for word in ("汇报","瑞士"))
                if name=="photo":
                    ok=ok and not actual[0]["body"]["date"]
                result.append(dict(case=name,passage=text,expected=want,passed=ok,response=data))
                print(name,"PASS" if ok else "REVIEW",places,"rejected",data["rejected"],flush=True)
                if name in ["visit","photo","first"] and ok:
                    saved.append(t.api("moments/write",dict(body=actual[0]["body"],preview_id=data["preview_id"],
                        scene=SCENE,index=0))["moment"])
            report=dict(cases=result)
            # Use the same fictional material in both flows. A correct work
            # proposal must not bring the adjacent private clause with it.
            report["work_boundaries"]=[]
            for label,passage,want in CASES:
                if label not in ("mixed","commands","family"):continue
                try:
                    work=t.api("distill/preview",dict(expected_endpoint=options.endpoint,expected_model=options.model,
                            expected_review=True,text=passage))["candidates"]
                    ok=(not work) if label=="family" else (
                        len(work)==1 and work[0]["source_quote"] in ("以后汇报先写结论。","以后汇报先写结论")
                        and work[0]["scenes"]==["core"] and work[0]["kind"]=="memory"
                        and not any(word in json.dumps(work,ensure_ascii=False) for word in ("大理","小林","瑞士","日出","洱海")))
                    report["work_boundaries"].append(dict(case=label,passed=ok,candidates=work))
                    print("Work boundary",label,"PASS" if ok else "REVIEW",flush=True)
                except AssertionError as exc:
                    report["work_boundaries"].append(dict(case=label,passed=False,error=str(exc)[:160]))
                    print("Work boundary",label,"REVIEW",str(exc)[:100],flush=True)
            if len(saved)>=2:
                try:
                    report['recap']=generate(records=[ref(m) for m in saved])["suggestions"][0]
                    assert report['recap']['origin']['references']==[m['id'] for m in saved]
                    print("Recap",report['recap']['body']['story'][:320],flush=True)
                except (IndexError,AssertionError) as exc:
                    report['recap_error']=str(exc)[:160]
                    print("Recap needs review",report['recap_error'],flush=True)
            assert not t.api("inbox")["candidates"]
    options.output.write_text(json.dumps(report,ensure_ascii=False,indent=2))
    print(sum(row['passed'] for row in result), "/",len(result),"matched places, counts, verified quotes and selected detail checks")

if __name__=="__main__":
    main()
