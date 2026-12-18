"""Extract development-only C++ repairs from pinned history, without a git checkout."""

import argparse
from pathlib import Path
import subprocess

from eval_suite import campaign

TIMING = "657d03d2bbbf8ee53be8a3a42a98ac223415bd96"
TRAVERSAL = "fdefb9320069dbfb3c5fc3443b27dc499f957e16"
FORMAT = "3283993e79d15501a23a145cb9e7f66a242b05c9"

TRIAL = """
#include "Core/Traversal/ScriptRun.h"
#include <cassert>

struct Host : ScriptHost {
    int advances=0;
    int advance(int value) override { ++advances; return value; }
    int noteDuration(int) override { return 0; }
    void playNote(const ScriptNote&) override {}
};
void check(int n, ScriptWrites mode, bool secondSlot=false) {
    RTScript s;
    s.functions.push_back({});
    NodeMap nodes;
    NodeStateTable table;
    table.prepare();
    ScriptMembers members{};
    using Op = ScriptOpcode;
    auto store = [&](int id, ScriptField field, int value) {
        s.instructions.emplace_back(Op::PushInt,id);
        s.instructions.emplace_back(Op::PushInt,value);
        s.instructions.emplace_back(Op::StoreNodeField,int(field));
    };
    for (int i=1;i<=n;++i) {
        nodes.sortedById.emplace_back().nodeID=i;
        store(i,ScriptField::Count,3);
    }
    store(1,ScriptField::Count,47);
    if (secondSlot) {
        store(1,ScriptField::SwitchCount,9);
    }
    s.instructions.emplace_back(Op::PushInt,1);
    s.instructions.emplace_back(Op::PushNodeField,int(ScriptField::Count));
    s.instructions.emplace_back(Op::Advance);
    s.instructions.emplace_back(Op::Return);
    ScriptRunContext ctx{s,nodes,table,members,{}};
    Host host;
    ctx.host=&host;
    ctx.writes=mode;
    ScriptRun run(ctx);
    const int result=run.call(0,{});
    const bool commit=mode==ScriptWrites::Commit;
    if (commit || n+secondSlot<=64) {
        assert(host.advances==1 && result==47);
    } else {
        assert(host.advances==0 && result==-1);
    }
    for(int i=1;i<=n;++i) {
        int expected=0;
        if (commit) {
            expected=3;
            if (i==1) {
                expected=47;
            }
        }
        assert(table.get(NodeStateSlot::Count,i)==expected);
    }
    int other=0;
    if (commit && secondSlot) {
        other=9;
    }
    assert(table.get(NodeStateSlot::SwitchCount,1)==other);
}
int main() {
    for (int n : {1, 32, 63, 64, 65, 87}) {
        for (bool second : {true,false}) {
            check(n,ScriptWrites::Trial,second);
            check(n,ScriptWrites::Commit,second);
        }
    }
}
"""

WEIGHTS = """
#include "Core/Traversal/WeightedPick.h"
#include "Core/Traversal/NodeStateTable.h"
#include <cassert>
#include <climits>

int main() {
    for(int x=0;x<300;++x) {
        WeightedPick p;
        p.tally(1,100);
        p.tally(2,-40);
        p.tally(2,35);
        p.tally(2,-5);
        p.tally(2,90);
        assert(p.totalWeight==125 && p.draw(x));
        assert(!p.accepts(1,100));
        assert(!p.accepts(2,-40));
        if (p.accepts(2,35)) { assert(x%125 < 35); }
        else {
            assert(x%125>=35 && !p.accepts(2,-5));
            assert(p.accepts(2,90));
        }
    }
    WeightedPick p;
    p.tally(2,100);
    p.tally(3,-1);
    assert(!p.draw(0));
    WeightedPick empty;
    empty.tally(2,0);
    assert(!empty.draw(0));
    WeightedPick gap;
    gap.tally(1,30);
    assert(gap.draw(40) && !gap.accepts(1,30));
#ifdef FINAL
    NodeStateTable t;
    t.prepare();
    for (auto slot : {NodeStateSlot::Count,NodeStateSlot::SwitchCount,NodeStateSlot::Trigger}) {
        t.set(slot,32,INT_MAX-1);
        for(int i=0;i<4;++i) { assert(t.increment(slot,32)==INT_MAX); }
        assert(t.get(slot,32)==INT_MAX && t.increment(slot,3)==1);
    }
    t.clear();
    assert(t.increment(NodeStateSlot::Count,32)==1);
    assert(t.get(NodeStateSlot::LastNode,32)==-1);
#endif
}
"""

TEXT = r"""
#include "Core/Script/ScriptTextFormat.h"
#include <cassert>
#include <cstring>
#include <sys/mman.h>
#include <unistd.h>
int main() {
    const auto page=sysconf(_SC_PAGESIZE);
    auto p=(char*)mmap(nullptr,2*page,PROT_READ|PROT_WRITE,MAP_PRIVATE|MAP_ANON,-1,0);
    assert(p!=MAP_FAILED && mprotect(p+page,page,PROT_NONE)==0);
    char out[16]={};
    assert(sequenceTreePrint(out,16,"%s:%d","ok",7)==4 && !strcmp(out,"ok:7"));
    assert(sequenceTreePrint(out,16,"%.*s",-1,"abcd")==4 && !strcmp(out,"abcd"));
    assert(sequenceTreePrint(out,16,"%.6s","xy")==2 && !strcmp(out,"xy"));
    auto s=p+page-4;
    memcpy(s,"abcd",4);
    assert(sequenceTreePrint(out,16,"%7.4s",s)==7 && !strcmp(out,"   abcd"));
    assert(sequenceTreePrint(out,16,"%.*s",0,s+4)==0 && !out[0]);
    out[3]='!';
    assert(sequenceTreePrint(out,3,"%.*s",4,s)==4 && !strcmp(out,"ab") && out[3]=='!');
    assert(sequenceTreePrint(nullptr,0,"%.4s",s)==4);
    munmap(p,2*page);
}
"""


DURATION = """
#include "Core/Model/GraphSnapshot.h"
#include <cassert>
#include <climits>
#include <cmath>

double computed(const ArrowInfo::Settings&, int, int);

int main() {
    ArrowInfo::Settings settings;
    GraphSnapshot::Node node;
    GraphSnapshot::Node::DanglingArrow dangling;
    GraphSnapshot::Connection connection;
    OrnamentInfo::Step step{};

    assert(connection.duration==-1 && dangling.duration==0 && node.alternativeArrowDuration==-1);
    assert(computed(settings,-1,5)==2.5);
    assert(settings.pitchOffsetFromDelta(settings,5,-200)==2);

    settings.yBinding=ArrowInfo::Binding::DurationBind;
    settings.yMillisecondsPerSpace=13;
    const double duration=computed(settings,1,-7);
    assert(std::abs(duration-3.41)<1e-12);

    connection.duration=duration;
    dangling.duration=duration;
    node.alternativeArrowDuration=duration;
    step.durationWeight=duration;

    assert(connection.duration==duration && dangling.duration==duration);
    assert(node.alternativeArrowDuration==duration && step.durationWeight==duration);
    assert(computed(settings,INT_MIN,INT_MAX)==3600000);

    settings.durationOverride=-2;
    assert(computed(settings,1,1)==0);
    settings.durationOverride=INT_MAX;
    assert(computed(settings,0,0)==3600000);
    settings.durationOverride=28;
    assert(computed(settings,3,3)==28);
}
"""

SECOND_UNIT = """
#include "Core/Model/GraphSnapshot.h"
double computed(const ArrowInfo::Settings& settings, int x, int y) {
    return settings.durationFromDelta(settings,x,y);
}
"""


def cases():
    return [
        (
            "timing",
            TIMING,
            ["Model/ArrowInfo.h", "Model/GraphSnapshot.h", "Model/OrnamentInfo.h"],
            "In the header-only model, sub-millisecond timing is lost. Preserve double precision "
            "from arrow duration calculation through connection, dangling and alternative arrow "
            "durations and ornament step duration weights. Clamp overrides except the -1 sentinel "
            "to [0, 3600000] ms. Preserve sentinel defaults, axis bindings, cap and pitch behavior. "
            "Keep existing public names and support multiple translation units.",
            DURATION,
            None,
        ),
        (
            "trial",
            TRAVERSAL,
            ["Traversal/ScriptRun.cpp", "Traversal/ScriptRun.h"],
            "A traversal preview can report success after silently dropping script writes. "
            "Return the existing fault result immediately on a 65th distinct (slot, node) write "
            "during a trial. Updating a key at capacity must still work. Preserve read-your-writes, "
            "isolation, and normal committed execution beyond 64 keys. Keep the fixed capacity and public API.",
            TRIAL,
            None,
        ),
        (
            "selection",
            TRAVERSAL,
            ["Traversal/WeightedPick.cpp", "Traversal/NodeStateTable.cpp"],
            "Negative probabilities distort traversal choices. Treat them as zero throughout selection, "
            "including when a new highest count limit is encountered. Only the highest limit participates. "
            "Preserve the minimum draw span of 100, existing public API and zero-total behavior.",
            WEIGHTS,
            "Keep that repair. Also fix traversal counters wrapping on long runs. Each increment "
            "must stop at INT_MAX, store and return the saturated count, and preserve other nodes, slots "
            "and reset behavior. Keep the API unchanged.",
        ),
        (
            "format",
            FORMAT,
            ["Script/ScriptTextFormat.cpp", "Script/ScriptTextFormat.h"],
            "Formatting a length-limited %s from a non-terminated slice can crash at a page boundary. "
            "Never read past the supplied precision, including zero. Preserve dynamic and negative "
            "precision, earlier terminators, padding, truncation, reported lengths and the public API.",
            TEXT,
            None,
        ),
    ]


def extract(repo, folder, revision, edits):
    def git(*args):
        return subprocess.check_output(["git", "-C", repo, *args])

    base = revision + "^"
    scope = "Source/Core"
    if revision == TIMING:
        scope = "Source/Core/Model"
    files = git("ls-tree", "-r", "--name-only", base, scope).decode().splitlines()
    for src in files:
        if revision == FORMAT and "ScriptTextFormat." not in src:
            continue
        dest = folder / "workspace" / src
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(git("show", base + ":" + src))
    for rel in edits:
        path = "Source/Core/" + rel
        dest = folder / "solution" / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(git("show", revision + ":" + path))
    return git("rev-parse", base).decode().strip()


def build(repo, out):
    out.mkdir(parents=True, exist_ok=False)
    groups = {"single": [], "session": []}
    for name, revision, edits, prompt, check, followup in cases():
        folder = out / ("repair_" + name)
        parent = extract(repo, folder, revision, edits)
        hidden = folder / "hidden"
        hidden.mkdir()
        (hidden / "check.cpp").write_text(check)
        family = name
        if revision == TIMING:
            (hidden / "peer.cpp").write_text(SECOND_UNIT)
            sources = "peer.cpp"
        elif revision == FORMAT:
            sources = "Source/Core/Script/ScriptTextFormat.cpp"
        else:
            family = "traversal"
            units = ["ScriptRun", "TraversalRule", "WeightedPick", "NodeRowMap", "NodeStateTable"]
            sources = " ".join("Source/Core/Traversal/" + f + ".cpp" for f in units)
        compile_cmd = f'TMPDIR="$PWD" c++ -std=c++20 -ISource {sources} check.cpp -o check'
        meta = dict(
            task_id=folder.name,
            language="cpp",
            split="evolve",
            prompt=prompt,
            test_command=compile_cmd + " -DFINAL && ./check",
            solution_commit=revision,
            parent_commit=parent,
        )
        mode = "single"
        if followup:
            mode = "session"
            meta.update(followups=[followup], checkpoints=[compile_cmd + " && ./check"])
        campaign.write(folder / "task.json", meta)
        groups[mode].append(dict(folder=folder.name, family=family))
    for mode, group in groups.items():
        campaign.load_tasks(out, group)
        campaign.write(out / (mode + ".json"), group)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repository", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    build(args.repository, args.out)
