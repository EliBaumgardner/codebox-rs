"""Post-selection property checks. Run both frozen arms and two trusted controls."""

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import tempfile
import sys
from promotion.common import digest, read, write, fingerprint
from eval_suite import workers
from guarded_rebuild import source, public_review

PROPERTIES = {
    "clip": r"""
for(int mask=0;mask<256;++mask)for(int a=-1;a<=9;++a)for(int b=-1;b<=9;++b){
  Ranges in;
  for(int x=0;x<8;++x)if(mask>>x&1)in.emplace_back(x,x+1);
  Ranges expected;
  for(int x=-1;x<9;++x){
    bool inside=x>=0&&x<8&&((mask>>x)&1);
    if(inside!=(x>=a&&x<b)){
       if(expected.empty()||expected.back().second!=x)expected.emplace_back(x,x+1);
       else ++expected.back().second;
    }
  }
  assert(toggle(in,a,b)==expected);
}
""",
    "tempo": r"""
Clock c;
long long r=0;
for(int i=0;i<100000;++i){
    if(i%719==0){ c.seek();r=0; }
    int ticks=(i*999983LL)%1000000001, rate=(i*874513LL)%1000000001;
    long long amount=r+1LL*ticks*rate;
    assert(c.step(ticks,rate)==amount/960);
    r=amount%960;
}
""",
    "rename": r"""
std::string names[]={"","a","b","c","d"};
for(int mask=0;mask<16;++mask)for(int options=0;options<256;++options){
   Assets a;
   for(int j=0;j<4;++j)if(mask>>j&1)a[names[j+1]]=j;
   auto b=a;
   auto i=names[(options&3)+1], j=names[((options>>2)&3)+1];
   auto k=names[((options>>4)&3)+1], l=names[(options>>6)+1];
   bool ok=i!=k&&j!=l&&a.count(i)&&a.count(k)&&(!a.count(j)||j==i||j==k)&&(!a.count(l)||l==i||l==k);
   if(ok){b.erase(i);b.erase(k);b[j]=a.at(i);b[l]=a.at(k);}
   assert(renameAssets(a,{{i,j},{k,l}})==ok&&a==b);
}
""",
    "quoted_log": r"""
for(int bits=0;bits<4096;++bits){
    std::string s;
    for(int j=0;j<6;++j)s+=std::array<char,4>{'\\',';',0,'x'}[(bits>>(2*j))&3];
    std::vector<std::string> expected;
    std::string tail;
    for(size_t j=0;j<s.size();++j){
        if(s[j]=='\\' && j+1<s.size())tail+=s[++j];
        else if(s[j]==';'){expected.push_back(tail);tail.clear();}
        else tail+=s[j];
    }
    Reader reader;
    std::vector<std::string> got;
    for(char c:s){
        auto batch=reader.push(std::string(1,c));
        got.insert(got.end(),batch.begin(),batch.end());
        assert(reader.push("").empty());
    }
    assert(expected==got&&reader.finish()==tail&&reader.finish().empty());
}
""",
    "migration": r"""
for(int ver=0;ver<4;++ver)for(int mask=0;mask<8;++mask)
for(int x:{-1,0,1,100,101,1000,1001})for(int y:{-101,-100,0,100,101}){
    State a{{"vendor",73}};
    if(mask&1)a["raw"]=x;if(mask&2)a["milli"]=x;if(mask&4)a["pan"]=y;
    auto b=a;int v=ver;
    bool ok=y>=-100&&y<=100&&x>=0&&((ver==1&&mask==5&&x<=100)||(ver==2&&mask==6&&x<=1000));
    if(ok&&v==1){b.erase("raw");b["milli"]=10*x;}
    assert(migrate(v,a)==ok&&v==(ok?2:ver)&&a==b);
}
""",
    "generations": r"""
Pending p;
std::set<Pending::Ticket> used;
for(int i=0;i<1500;++i){
    auto a=p.begin(i),b=p.begin(i+1),c=p.begin(i);
    assert(used.insert(a).second&&used.insert(b).second&&used.insert(c).second);
    assert(!p.complete(i,a,[]{assert(false);}));
    int hits=0;Pending::Ticket d{};
    assert(p.complete(i,c,[&]{++hits;d=p.begin(i);assert(used.insert(d).second);p.cancel(i+1);}));
    assert(!p.complete(i+1,b,[&]{++hits;}));
    assert(p.complete(i,d,[&]{++hits;})&&hits==2);
    assert(!p.complete(i,d,[]{assert(false);}));
}
""",
}


def stress(root, out):
    out.mkdir()
    tasks = read(root / "manifest.json")["tasks"]
    results = read(root / "result.json")
    if not all(r["verified"] for r in results["rows"]):
        raise ValueError("only completed suites")
    write(
        out / "plan.json",
        dict(
            properties=fingerprint(PROPERTIES),
            results=fingerprint(results),
            script=digest(Path(__file__)),
        ),
    )

    def check(job):
        t, mode = job
        f = Path(t["folder"])
        name = t["id"]
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            (d / "hidden").mkdir()
            here = d / "project"
            here.mkdir()
            if mode in ("solution", "alternative"):
                files = {**source(f / "workspace"), **source(f / mode)}
            else:
                files = source(root / "score" / name / mode / "submission")
                decision = read(root / "work" / name / mode / "decision.json")
                expected = (
                    decision["snapshot"]
                    if mode == "ordinary"
                    else decision["drafts"][-1]["snapshot"]
                )
                if fingerprint(files) != expected:
                    raise ValueError("source drift")
            for p in ("unit.hpp", "api.hpp"):
                (here / p).write_text(files[p])
            (here / "probe.cpp").write_text(
                '#include "unit.hpp"\nint main(){\n'
                + PROPERTIES[name]
                + '\nstd::puts("exercised");}\n'
            )
            log = out / (name + "-" + mode + ".log")
            verdict = workers.grade(
                dict(image=public_review.IMAGE),
                dict(
                    folder=str(d),
                    test_command="g++ -std=c++20 -pthread -I. probe.cpp -o /tmp/probe && timeout 8 /tmp/probe",
                    test_timeout_sec=35,
                ),
                here,
                log,
            )
            return dict(
                task=name,
                mode=mode,
                passed=verdict == "pass"
                and "exercised" in log.read_text(errors="replace").splitlines(),
            )

    with ThreadPoolExecutor(max_workers=4) as pool:
        report = list(
            pool.map(
                check,
                [(t, m) for t in tasks for m in ("solution", "alternative", "ordinary", "rebuild")],
            )
        )
    write(out / "results.json", report)
    print([r for r in report if not r["passed"]], len(report))


if __name__ == "__main__":
    stress(*map(Path, sys.argv[1:]))
