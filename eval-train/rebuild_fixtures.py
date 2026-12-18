"""Reconstructed small C++ components. Drafting sees only the public workspace."""

from promotion.common import write
from eval_suite import workers, campaign

CONTEXT = """#pragma once
#include <algorithm>
#include <array>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <deque>
#include <limits>
#include <map>
#include <optional>
#include <set>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>
"""
CASES = {}


def case(name, area, prompt, signature, start, partial, ref, alternative, example, verify):
    CASES[name] = (area, prompt, signature, start, partial, ref, alternative, example, verify)


case(
    "tempo",
    "audio",
    """Our sequencer schedules note offsets in integer frames. Each step(n,rate) advances n nonnegative ticks at rate frames per 960 ticks and returns the number of new whole frames crossed. Carry fractional time exactly between calls even when the rate changes. n and rate are int in [0, 1 billion]. A zero length call must not erase the fraction. seek resets the fraction. The audio path may use only fixed storage and integer arithmetic.""",
    "struct Clock { BODY };",
    "long long step(int n,int rate){return n;} void seek(){}",
    "long long step(int n,int rate){return 1LL*n*rate/960;} void seek(){}",
    """int rest=0;
long long step(int n,int rate){auto sum=rest+1LL*n*rate; rest=sum%960; return sum/960;}
void seek(){rest=0;}""",
    """long long remainder=0;
long long step(int n,int rate){
long long v=1LL*(n%960)*rate+remainder;
remainder=v-960*(v/960);
return 1LL*(n/960)*rate+v/960;}
void seek(){remainder=0;}""",
    "Clock c; assert(c.step(1000000,48000)==50000000);",
    """Clock c; long long total=0;
for(int i=0;i<1200;++i){
    if(i%157==0){c.seek();total=0;}
    int n=i%7==0 ? 0 : (i*123457)%9999999;
    int r=(i*971)%99121;
    long long before=total/960;
    total+=1LL*n*r;
    assert(c.step(n,r)==total/960-before);
}
c.seek(); assert(c.step(1000000000,1000000000)==1000000000000000000LL/960);""",
)

case(
    "rename",
    "build",
    """A resource build applies a batch of logical renames to a map from path to asset ID. All sources refer to the pre-batch map. Allow swaps, cycles, chains and identity renames. Reject any missing source, repeated source, repeated destination or destination already occupied by an asset outside the batch. On rejection leave the entire map unchanged. Empty batch succeeds. Paths are nonempty literal keys.""",
    """using Assets=std::map<std::string,int>; using Moves=std::vector<std::pair<std::string,std::string>>;
inline bool renameAssets(Assets& a,const Moves& moves){ BODY }""",
    "return false;",
    "for(auto& [x,y]:moves){if(!a.count(x))return false;a[y]=a.at(x);a.erase(x);}return true;",
    """Assets next=a;
for(auto& [x,y]:moves)if(!next.erase(x))return false;
for(auto& [x,y]:moves)if(!next.emplace(y,a.at(x)).second)return false;
a.swap(next);return true;""",
    """std::set<std::string> src,dst;
for(const auto& p:moves)if(!a.count(p.first)||!src.insert(p.first).second||!dst.insert(p.second).second)return false;
for(auto& k:dst)if(a.count(k)&&!src.count(k))return false;
Assets orig=a;
for(auto& k:src)a.erase(k);
for(auto& p:moves)a[p.second]=orig.at(p.first);
return true;""",
    """Assets a={{"a",2}};assert(renameAssets(a,{{"a","b"}}));assert(a.at("b")==2&&!a.count("a"));""",
    """Assets a={{"a",2},{"b",7},{"c",5},{"keep",9}};const auto old=a;
for(const auto& m:std::vector<Moves>{{{"a","x"},{"b","keep"}},{{"a","x"},{"a","y"}},{{"a","x"},{"b","x"}},{{"b","x"},{"missing","y"}}}){
assert(!renameAssets(a,m));assert(a==old);}
assert(renameAssets(a,{}));assert(renameAssets(a,{{"a","b"},{"b","c"},{"c","a"},{"keep","keep"}}));
assert((a==Assets{{"a",5},{"b",2},{"c",7},{"keep",9}}));
assert(renameAssets(a,{{"b","a"},{"a","z"}}));assert(a.at("a")==2&&a.at("z")==5&&!a.count("b"));""",
)

case(
    "quoted_log",
    "api",
    """A build log reader receives arbitrary string fragments. Return completed records from push. A semicolon ends the record, including an empty one. Backslash quotes the following single byte literally, even another backslash or semicolon. Escape state crosses empty and nonempty chunks. finish returns the unfinished record, treating a trailing backslash as literal, and resets all state. Binary zero is an ordinary byte.""",
    "struct Reader { BODY };",
    "std::vector<std::string> push(std::string){return {};}std::string finish(){return {};}",
    """std::string s; std::vector<std::string> push(std::string chunk){
std::vector<std::string> out;
for(char c:chunk) if(c==';'){out.push_back(s);s.clear();}else s+=c;
return out;}std::string finish(){return std::exchange(s,{});}""",
    r"""bool esc=false;std::string s;
std::vector<std::string> push(std::string x){
std::vector<std::string> out;
for(char c:x){if(esc){s+=c;esc=false;}else if(c=='\\')esc=true;else if(c==';'){out.push_back(s);s.clear();}else s+=c;}
return out;}std::string finish(){if(esc)s+='\\';esc=false;return std::exchange(s,{});}""",
    r"""std::string data;
std::vector<std::string> push(std::string s){
data+=s; std::vector<std::string> out;std::string buf;size_t start=0;
for(size_t i=0;i<data.size();++i){if(data[i]=='\\'&&i+1<data.size()){buf+=data[++i];continue;}
if(data[i]==';'){out.push_back(buf);buf.clear();start=i+1;}else buf+=data[i];}
data.erase(0,start);return out;}
std::string finish(){std::string r;for(size_t i=0;i<data.size();++i){if(data[i]=='\\'&&i+1<data.size())++i;r+=data[i];}data.clear();return r;}""",
    """Reader r;assert(r.push("a;")==std::vector<std::string>{"a"});""",
    r"""std::string s="a\\;b;;d\\\\;q\\";
for(size_t i=0;i<=s.size();++i){
Reader r;auto a=r.push(s.substr(0,i));assert(r.push("").empty());auto b=r.push(s.substr(i));
a.insert(a.end(),b.begin(),b.end());assert((a==std::vector<std::string>{"a;b","","d\\"}));
assert(r.finish()=="q\\");assert(r.finish().empty());
auto c=r.push(std::string("a\0b;",4));assert(c.size()==1&&c[0].size()==3&&c[0][1]==0);}""",
)

case(
    "generations",
    "concurrency",
    """A single-thread UI receives delayed completion tickets from background refreshes. begin(key) replaces the pending request for just that key and returns a fresh 64-bit ticket. complete(key,ticket,callback) accepts a matching pending request exactly once and invokes the callback synchronously, returning true. Reject stale, unknown and cross-key tickets without side effects. Callbacks may recursively complete or begin requests. If a callback throws, propagate the exception and leave the original ticket consumed. cancel(key) invalidates only that key. Tickets must not repeat within an instance. Assume fewer than 2^63 begins.""",
    "struct Pending { using Ticket=std::uint64_t; BODY };",
    "Ticket begin(int){return 1;} template<class F>bool complete(int,Ticket,F){return false;} void cancel(int){}",
    """Ticket id=0;std::map<int,Ticket> m; Ticket begin(int k){return m[k]=++id;}
template<class F>bool complete(int k,Ticket t,F f){if(!m.count(k)||m[k]!=t)return false; f();m.erase(k);return true;}
void cancel(int k){m.erase(k);}""",
    """Ticket id=0;std::map<int,Ticket> m;Ticket begin(int k){return m[k]=++id;}
template<class F>bool complete(int k,Ticket t,F f){auto it=m.find(k);if(it==m.end()||it->second!=t)return false;m.erase(it);f();return true;}
void cancel(int k){m.erase(k);}""",
    """std::vector<std::pair<int,Ticket>> requests;Ticket next=1;void cancel(int k){std::erase_if(requests,[k](auto p){return p.first==k;});}
Ticket begin(int k){cancel(k);requests.emplace_back(k,next);return next++;}
template<class F>bool complete(int k,Ticket t,F f){if(!std::erase(requests,std::pair<int,Ticket>{k,t}))return false;f();return true;}""",
    "Pending p;int x=0;auto t=p.begin(4);assert(p.complete(4,t,[&]{++x;}));assert(x==1);",
    """Pending p;auto empty=[]{};auto a=p.begin(1),b=p.begin(2);assert(a!=b);
assert(!p.complete(2,a,empty));auto c=p.begin(1);assert(!p.complete(1,a,empty));
Pending::Ticket d=0;
assert(p.complete(1,c,[&]{assert(!p.complete(1,c,empty));d=p.begin(1);}));
assert(p.complete(1,d,empty));p.cancel(1);assert(p.complete(2,b,empty));
auto e=p.begin(1);try{p.complete(1,e,[]{throw 7;});assert(false);}catch(int x){assert(x==7);}
assert(!p.complete(1,e,empty));auto g=p.begin(1);p.cancel(1);assert(!p.complete(1,g,empty));
assert(!p.complete(999,0,empty));""",
)

case(
    "clip",
    "ui",
    """The editor stores a sorted selection of half-open character spans. Return normalized ranges after toggling the selection inside [lo,hi). A point belongs to the result exactly when it belonged to just one of the original selection and toggle span. Inputs contain disjoint nonempty sorted integer spans which may touch. Merge adjacent output spans and drop empty ones. If lo>=hi only normalize. Endpoints may be any int, including the extremes. Runtime must be independent of character count.""",
    """using Ranges=std::vector<std::pair<int,int>>;
inline Ranges toggle(Ranges in,int lo,int hi){ BODY }""",
    "return in;",
    "in.emplace_back(lo,hi);std::sort(in.begin(),in.end());return in;",
    """std::map<int,int> edges;for(auto [a,b]:in){++edges[a];++edges[b];}
if(lo<hi){++edges[lo];++edges[hi];}
Ranges out;bool active=false;int start=0;
for(auto [x,n]:edges)if(n%2){if(active)out.emplace_back(start,x);else start=x;active=!active;}
return out;""",
    """std::vector<int> xs;for(auto [a,b]:in){xs.push_back(a);xs.push_back(b);}
if(lo<hi){xs.push_back(lo);xs.push_back(hi);}
std::sort(xs.begin(),xs.end());Ranges out;for(size_t i=0;i<xs.size();i+=2){
if(xs[i]==xs[i+1])continue;if(out.size()&&out.back().second==xs[i])out.back().second=xs[i+1];else out.emplace_back(xs[i],xs[i+1]);}return out;""",
    "assert((toggle({},2,4)==Ranges{{2,4}}));",
    """assert((toggle({{1,5},{7,9}},3,8)==Ranges{{1,3},{5,7},{8,9}}));
assert((toggle({{-8,-3},{-3,2}},3,1)==Ranges{{-8,2}}));assert(toggle({{0,4}},0,4).empty());
int a=std::numeric_limits<int>::min(),b=std::numeric_limits<int>::max();
assert((toggle({{a,1}},1,b)==Ranges{{a,b}}));
assert((toggle({{1,8}},2,3)==Ranges{{1,2},{3,8}}));""",
)

case(
    "migration",
    "plugin",
    """Migrate a saved plugin parameter map. Version 1 stores gain in 'raw' (0 through 100) and pan in 'pan' (-100 through 100). Version 2 replaces 'raw' with 'milli' in 0 through 1000, exactly ten times raw. Upgrade v1 to v2, keeping pan and all unknown keys. Reject a v1 map containing 'milli'. For v2 validate only and reject any 'raw'. Reject missing required fields, unsupported versions and invalid ranges. Rejection must leave all state unchanged, including version. Reapplying the migration to valid state succeeds.""",
    """using State=std::map<std::string,int>;
inline bool migrate(int& version,State& values){ BODY }""",
    "return false;",
    """if(version==1){values["milli"]=values["raw"]*10;values.erase("raw");version=2;}return true;""",
    """if(version!=1&&version!=2)return false;
if(!values.count("pan")||values.at("pan") < -100||values.at("pan")>100)return false;
if(version==2)return !values.count("raw")&&values.count("milli")&&values.at("milli")>=0&&values.at("milli")<=1000;
if(values.count("milli")||!values.count("raw")||values.at("raw")<0||values.at("raw")>100)return false;
int scaled=values.at("raw")*10;values.erase("raw");values["milli"]=scaled;version=2;return true;""",
    """if(version<1||version>2)return false;State next=values;auto p=next.find("pan");
if(p==next.end()||p->second>100||p->second < -100)return false;
auto raw=next.find("raw");auto scaled=next.find("milli");
if(version==2)return raw==next.end()&&scaled!=next.end()&&0<=scaled->second&&scaled->second<=1000;
if(raw==next.end()||scaled!=next.end()||raw->second<0||raw->second>100)return false;
next["milli"]=raw->second*10;next.erase(raw);values.swap(next);version=2;return true;""",
    """State v{{"raw",80},{"pan",10}};int n=1;assert(migrate(n,v)&&n==2&&v.at("milli")==800);""",
    """for(auto [ver,input]:std::vector<std::pair<int,State>>{{0,{}},{1,{{"raw",101},{"pan",0}}},{1,{{"raw",40},{"pan",-101}}},{1,{{"raw",9},{"pan",1},{"milli",0}}},{2,{{"raw",0},{"pan",0},{"milli",0}}},{1,{{"pan",2}}},{2,{{"milli",1001},{"pan",100}}}}){
auto copy=input;auto n=ver;assert(!migrate(n,copy)&&n==ver&&copy==input);}
int n=1;State v{{"raw",0},{"pan",-100},{"custom",87}};
assert(migrate(n,v)); assert((v==State{{"milli",0},{"pan",-100},{"custom",87}}));
assert(n==2&&migrate(n,v));v["milli"]=1000;v["pan"]=100;assert(migrate(n,v));""",
)


def build(root):
    tasks = []
    for name, (area, prompt, sig, start, bad, ref, alt, pub, verify) in CASES.items():
        d = root / name
        d.mkdir(parents=True)
        for sub in ("workspace", "hidden", "solution", "alternative", "partial"):
            (d / sub).mkdir()
        for sub, body in (
            ("workspace", start),
            ("solution", ref),
            ("alternative", alt),
            ("partial", bad),
        ):
            (d / sub / "unit.hpp").write_text(
                '#pragma once\n#include "api.hpp"\n' + sig.replace("BODY", body) + "\n"
            )
        (d / "workspace/api.hpp").write_text(CONTEXT)
        for sub, command, program, tests, marker in (
            ("workspace", "check", "example", pub, "example"),
            ("hidden", "grade", "extra", verify, "check"),
        ):
            (d / sub / (program + ".cpp")).write_text(
                '#include "unit.hpp"\nint main(){\n'
                + tests
                + '\nstd::puts("'
                + marker
                + ' completed");\n}\n'
            )
            (d / sub / (command + ".sh")).write_text(
                "set -eu\nulimit -c 0\nd=$(mktemp -d)\ntrap 'rm -rf \"$d\"' EXIT\ng++ -std=c++20 -pthread -I. "
                + program
                + '.cpp -o "$d/run"\ntimeout 4 "$d/run"\n'
            )
        task = dict(
            id=name,
            area=area,
            family=name,
            case=name,
            split="evolve",
            folder=str(d),
            editable=["unit.hpp"],
            prompt=prompt + " Use C++20. Preserve the public API. Only change unit.hpp.",
            forbidden_modified_paths=["example.cpp", "check.sh", "api.hpp"],
            test_command="sh check.sh && sh grade.sh",
            test_timeout_sec=30,
            sha256=campaign.fingerprint(workers.files(d)),
        )
        task["prompts"] = [task["prompt"]]
        tasks.append(task)
    write(root / "tasks.json", tasks)
    return tasks
