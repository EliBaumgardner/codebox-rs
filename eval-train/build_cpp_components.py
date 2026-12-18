"""Extract public development components from immutable revisions. Run in a fresh folder."""

import argparse
import subprocess
import json
import os
from pathlib import Path


def source(repo, rev, f):
    return subprocess.check_output(
        ["git", "-C", repos / repo, "show", rev + ":Source/" + f], text=True
    )


def store(p, s):
    p.parent.mkdir(exist_ok=True, parents=True)
    p.write_text(s)


def build(name, request, files, edits, public, checks, alt, bad):
    d = Path("tasks") / name
    locked = sorted(set(files) - set(edits)) + ["example.cpp", "check.sh"]
    cc = "g++ -std=c++20 -I. -O2 -pthread -Wno-attributes " + " ".join(
        n for n in edits if n.endswith(".cpp")
    )
    run = "set -eu\nulimit -c 0\n" + cc + " example.cpp -o /tmp/example\n/tmp/example\n"
    for f, s in files.items():
        store(d / "workspace" / f, s)
    for f, s in edits.items():
        store(d / "solution" / f, s)
    for f, s in alt.items():
        store(Path("controls") / name / "alt" / f, s)
    for f, s in bad.items():
        store(Path("controls") / name / "bad" / f, s)
    store(d / "workspace/example.cpp", public)
    store(d / "workspace/check.sh", run)
    store(d / "hidden/coverage.cpp", checks)
    meta = dict(
        task_id=name,
        language="cpp",
        split="evolve",
        forbidden_modified_paths=locked,
        prompt=request
        + " Work in the supplied C++20 workspace. Save your changes on disk in "
        + ", ".join(edits)
        + ". Keep the public API and other files intact. Run sh check.sh for a public example. Grading also tests other inputs under the same requirements.",
        test_command="sh check.sh && "
        + cc
        + " coverage.cpp -o /tmp/coverage && /tmp/coverage",
    )
    store(d / "task.json", json.dumps(meta, indent=2) + "\n")


def allocation_guard():
    return """
#include <cstdlib>
#include <new>
static bool realtime = false;
void* operator new(std::size_t n) {
    if(realtime) std::abort();
    if (auto p=std::malloc(n?n:1)) return p;
    throw std::bad_alloc();
}
void* operator new[](std::size_t n){ return ::operator new(n); }
void operator delete(void* p) noexcept { std::free(p); }
void operator delete[](void* p) noexcept { std::free(p); }
void operator delete(void* p,std::size_t) noexcept { std::free(p); }
void operator delete[](void* p,std::size_t) noexcept { std::free(p); }
"""


def row():
    path = "Processor/Playback/Dispatch/NodeRowMap"
    h = source("SequenceTree", "e637b7e", path + ".h")
    cpp = source("SequenceTree", "e637b7e", path + ".cpp")
    start = (
        cpp[: cpp.index("void NodeRowMap::clear")]
        + """
void NodeRowMap::clear() noexcept {}
std::size_t NodeRowMap::findSlot(int) const noexcept {return 0;}
int NodeRowMap::find(int) const noexcept {return -1;}
int NodeRowMap::claim(int) noexcept {return -1;}
"""
    )
    example = """#include "NodeRowMap.h"
#include <cassert>
int main(){
    NodeRowMap map;
    assert(map.claim(11)==0 && map.claim(4)==1);
    assert(map.claim(11)==0 && map.contains(4));
    map.clear();
    assert(!map.contains(11));
}
"""
    tests = (
        """#include "NodeRowMap.h"
#include <cassert>
#include <climits>
"""
        + allocation_guard()
        + """
int main(){
    NodeRowMap map;
    realtime=true;
    for (int epoch=0; epoch<4; ++epoch) {
        assert(map.getRowCount()==0);
        assert(map.claim(-1)==-1 && map.find(INT_MIN)==-1 && map.claim(-42)==-1);
        int base=INT_MAX-epoch;
        for(int i=0;i<map.maxRows;i++) {
            int key=base-i*map.keyCapacity;
            assert(!map.contains(key));
            assert(map.claim(key)==i && map.getRowCount()==i+1);
        }
        assert(map.claim(20000)==-1 && map.find(20000)==-1);
        for(int i=map.maxRows-1;i>=0;i--) {
            int key=base-i*map.keyCapacity;
            assert(map.find(key)==i && map.claim(key)==i);
        }
        map.clear(); map.clear();
        for(int i=0;i<map.maxRows;i++) assert(map.find(base-i*map.keyCapacity)==-1);
        assert(map.claim(0)==0 && map.contains(0)); map.clear();
    }
    realtime=false;
}
"""
    )
    bad = cpp.replace(
        "if (keys[slot] == nodeId) {",
        "if (rowCount == maxRows) return -1;\n    if (keys[slot] == nodeId) {",
    )
    alt = cpp.replace(
        "slot = (slot + 1) & (keyCapacity - 1);", "slot = (slot + 3) % keyCapacity;"
    )
    build(
        "chord_rows",
        "Restore the missing NodeRowMap operations for chord traversal. A row is the zero-based order of first successful claim since clear. A repeated claim must return the same row even when full. Missing lookups, negative IDs and new claims beyond maxRows return -1 without changing state. Support every nonnegative int, including hash collisions. Use the existing preallocated storage with expected constant time lookup and claim. No allocation after construction.",
        {"NodeRowMap.h": h, "NodeRowMap.cpp": start},
        {"NodeRowMap.cpp": cpp},
        example,
        tests,
        {"NodeRowMap.cpp": alt},
        {"NodeRowMap.cpp": bad},
    )


def publication():
    def files(rev):
        return {
            "Audio/CorpusPublisher." + ext: source(
                "Kit-Cat", rev, "Audio/CorpusPublisher." + ext
            )
            for ext in ("h", "cpp")
        }

    before = files("c8b9375")
    fix = files("2e1b94d")
    before["Analysis/CorpusAnalysis.h"] = """#pragma once
#include <cstdint>
struct CorpusAnalysis { struct Result { std::uint64_t generation=0; }; };
"""
    before["juce_events/juce_events.h"] = """#pragma once
#include <algorithm>
#include <vector>
#define JUCE_DECLARE_NON_COPYABLE(X) X(const X&)=delete; X& operator=(const X&)=delete;
// Deterministic message-thread subset. Each pump delivers one tick to every active timer.
namespace juce {
class Timer {
    inline static std::vector<Timer*> active;
public:
    virtual ~Timer(){ stopTimer(); }
    virtual void timerCallback()=0;
    void startTimer(int){ if(!isTimerRunning()) active.push_back(this); }
    void stopTimer(){std::erase(active,this);}
    bool isTimerRunning() const {return std::find(active.begin(),active.end(),this)!=active.end();}
    static void callPendingTimersSynchronously(){
        auto snapshot=active;
        for(auto* p:snapshot) if(std::find(active.begin(),active.end(),p)!=active.end()) p->timerCallback();
    }
    static auto activeCount(){return active.size();}
};
}
"""
    common = """#include "Audio/CorpusPublisher.h"
#include <juce_events/juce_events.h>
#include <cassert>
#include <type_traits>
using Data=CorpusAnalysis::Result;
"""
    public = (
        common
        + """
int main(){
    CorpusPublisher p;
    p.publish(std::make_shared<Data>());
    std::weak_ptr<const Data> old=p.publishedCorpus;
    {
        CorpusPublisher::BlockScope b{p};
        p.publish(std::make_shared<Data>());
        assert(!old.expired() && b.corpus->generation==1);
    }
    juce::Timer::callPendingTimersSynchronously();
    assert(old.expired());
}
"""
    )
    checks = (
        common
        + """
#include <thread>
#include <future>
const auto mainThread = std::this_thread::get_id();
std::shared_ptr<Data> makeData(){
    return {new Data,[](Data* p){assert(std::this_thread::get_id()==mainThread); delete p;}};
}
void tick(){juce::Timer::callPendingTimersSynchronously();}
int main(){
    assert(!std::is_copy_constructible_v<CorpusPublisher::BlockScope>);
    assert(!std::is_copy_assignable_v<CorpusPublisher::BlockScope>);
    {
        CorpusPublisher p;
        {CorpusPublisher::BlockScope empty{p}; assert(!empty.corpus);}
        p.publish(makeData());
        std::weak_ptr<const Data> unused=p.publishedCorpus;
        p.publish(makeData());
        assert(unused.expired());
        std::weak_ptr<const Data> old=p.publishedCorpus;
        std::promise<void> inside, resume;
        std::thread audio([&]{
            CorpusPublisher::BlockScope b{p};
            inside.set_value();
            resume.get_future().wait();
            assert(b.corpus && b.corpus->generation==2);
        });
        inside.get_future().wait();
        p.publish(makeData());
        p.publish(makeData());
        tick(); tick();
        assert(!old.expired());
        resume.set_value(); audio.join();
        {
            CorpusPublisher::BlockScope next{p};
            assert(next.corpus==p.publishedCorpus.get() && next.corpus->generation==4);
            std::weak_ptr<const Data> recent=p.publishedCorpus;
            p.publish(makeData());
            tick();
            assert(old.expired() && !recent.expired());
        }
        tick();
        assert(juce::Timer::activeCount()==0);
        {CorpusPublisher::BlockScope b{p};p.publish(makeData());}
    }
    tick();
    assert(juce::Timer::activeCount()==0);
}
"""
    )
    name = "Audio/CorpusPublisher.cpp"
    bad = fix[name].replace(
        "epoch > entry.retiredAtEpoch", "epoch % 2 == 0 && epoch > entry.retiredAtEpoch"
    )
    alt = fix[name].replace(
        "std::erase_if(retiredCorpora, [epoch](const RetiredCorpus& entry) { return epoch > entry.retiredAtEpoch; });",
        "for (auto i=retiredCorpora.begin(); i!=retiredCorpora.end();) { if(i->retiredAtEpoch < epoch) i=retiredCorpora.erase(i); else ++i; }",
    )
    build(
        "corpus_lifetime",
        "Fix a playback memory retention bug. Replacing a corpus during playback must keep it alive through the block that may read it. Release the publisher’s retired ownership on the message thread by the first timer tick after that block ends, even if a newer block is already active and no more publications occur. Retire immediately when idle. Single audio reader, non-overlapping blocks. Preserve generation numbering. Keep allocation, locking, callbacks and destruction off the audio path. Make BlockScope noncopyable. Use the supplied juce_events/juce_events.h message timer interface and stop timers when no work remains, including on shutdown.",
        before,
        fix,
        public,
        checks,
        dict(fix, **{name: alt}),
        dict(fix, **{name: bad}),
    )


def matcher():
    h = source("Kit-Cat", "2e1b94d", "Audio/TargetMatcher.h")
    cpp = source("Kit-Cat", "2e1b94d", "Audio/TargetMatcher.cpp")
    begin = cpp.index("{", cpp.index("TargetMatcher::MatchResult TargetMatcher::match"))
    end = cpp.index("void TargetMatcher::reset")
    removed = cpp[:begin] + "{\n    return {};\n}\n\n" + cpp[end:]
    stubs = """#pragma once
#include <cstdint>
#include <cstddef>
#include <vector>
#include <array>
namespace juce {template<class T> struct Point{T x{},y{};};}
struct SliceAnalysis {
    static constexpr double voicedConfidence=0.3, semitonesPerOctave=12;
    struct Slice{double pitchConfidence=0;};
};
struct CorpusAnalysis {
    struct KDTreeNode {int sliceIndex=-1, leftChild=-1, rightChild=-1, splitDim=0; double splitValue=0;};
    struct Slice {int fileIndex=0; SliceAnalysis::Slice sound; juce::Point<float> position;};
    struct Result {
        std::vector<Slice> slices;
        std::vector<KDTreeNode> kdTree;
        std::vector<double> mfccMean,mfccStdDev,pitchNotes,standardizedMfccs;
    };
};
"""
    ta = """#pragma once
#include <array>
struct TargetAnalyser {
    static constexpr int maximumCoefficients=40;
    struct TargetFeatures {
        float rms=0;
        double pitchNote=0,pitchConfidence=0;
        int coefficientCount=0;
        std::array<double,maximumCoefficients> mfccs{};
    };
};
"""
    common = """#include "Audio/TargetMatcher.h"
#include <cassert>
#include <algorithm>
#include <cmath>
#include <numeric>
using Result=CorpusAnalysis::Result;
using Features=TargetAnalyser::TargetFeatures;
"""
    public = (
        common
        + """
int main(){
    TargetMatcher m;
    Result c;
    c.mfccMean={0,0};c.mfccStdDev={1,1};c.pitchNotes={0,0};
    c.standardizedMfccs={0,0,0,4};c.slices.resize(2);
    c.kdTree={{0,-1,1,1,0},{1,-1,-1,1,4}};
    Features f;f.coefficientCount=2;f.mfccs[1]=3.8;
    assert(m.match(f,c,0,1,0).sliceIndex==1);
}
"""
    )
    checks = (
        common
        + allocation_guard()
        + """
#include <random>
#include <set>
int tree(Result& c,std::vector<int> ids,int level){
    if(ids.empty()) return -1;
    int cols=c.mfccMean.size(),axis=1+level%(cols-1),n=ids.size()/2;
    auto val=[&](int x){return c.standardizedMfccs[x*cols+axis];};
    std::sort(ids.begin(),ids.end(),[&](int a,int b){return val(a)<val(b);});
    int pos=c.kdTree.size();c.kdTree.push_back({ids[n],-1,-1,axis,val(ids[n])});
    int left=tree(c,{ids.begin(),ids.begin()+n},level+1);
    int right=tree(c,{ids.begin()+n+1,ids.end()},level+1);
    c.kdTree[pos].leftChild=left;c.kdTree[pos].rightChild=right;
    return pos;
}
int main(){
    TargetMatcher m; Features f; Result empty;
    assert(m.match(f,empty,1,1,0).sliceIndex==-1);
    std::mt19937 rng(231407);
    auto draw=[&](){return (rng()%100003+1)/100005.;};
    for(int cols:{2,5,13,40}){
        Result c;
        int count=127;
        for(int i=0;i<cols;i++){c.mfccMean.push_back(3*draw());c.mfccStdDev.push_back(.5+draw());}
        for(int i=0;i<count;i++){
            c.pitchNotes.push_back(20+70*draw());
            c.slices.push_back({0,{i%5==0?.1:.9},{i/128.f,1-i/128.f}});
            for(int j=0;j<cols;j++) c.standardizedMfccs.push_back(4*draw()-2);
        }
        std::vector<int> ids(count); std::iota(ids.begin(),ids.end(),0);
        tree(c,ids,0);
        auto broken=c;broken.mfccMean.resize(41);
        assert(m.match(f,broken,0,1,0).sliceIndex==-1);
        m.reset();std::vector<int> recent;
        f.coefficientCount=40; f.rms=.375f;
        for(int j=1;j<cols;j++) f.mfccs[j]=c.mfccMean[j]+(4*draw()-2)*c.mfccStdDev[j];
        std::set<int> sampled;
        for(int trial=0;trial<180;++trial){
            if(trial>=30 && trial%4==0)for(int j=1;j<cols;j++) f.mfccs[j]=c.mfccMean[j]+(4*draw()-2)*c.mfccStdDev[j];
            f.mfccs[0]=trial*12;
            f.pitchConfidence=trial%3?.9:.1;
            f.pitchNote=55+draw()*5;
            double w=trial<30?0.:trial%2?.94:.36,pen=trial<30?0.:.8;
            int k=trial<30?4:trial%7?1:19;
            std::vector<std::pair<double,int>> order;
            for(int i=0;i<count;i++){
                double sum=0;
                for(int j=1;j<cols;j++){
                    double x=(f.mfccs[j]-c.mfccMean[j])/c.mfccStdDev[j]-c.standardizedMfccs[i*cols+j];
                    sum+=x*x;
                }
                if(f.pitchConfidence>.3 && c.slices[i].sound.pitchConfidence>.3){
                    double d=(f.pitchNote-c.pitchNotes[i])/12.;
                    sum=(1-w)*sum+10*w*d*d;
                }
                if(std::find(recent.begin(),recent.end(),i)!=recent.end())sum*=1+4*pen;
                order.push_back({sum,i});
            }
            std::sort(order.begin(),order.end());
            realtime=true;
            auto result=m.match(f,c,w,k,pen);
            realtime=false;
            int x=result.sliceIndex;
            assert(x>=0 && x<count && result.rms==f.rms);
            assert(result.mapPosition.x==c.slices[x].position.x && result.mapPosition.y==c.slices[x].position.y);
            assert(std::any_of(order.begin(),order.begin()+std::min(k,16),[&](auto v){return v.second==x;}));
            if(trial<30)sampled.insert(x);
            recent.push_back(x);if(recent.size()>8)recent.erase(recent.begin());
        }
        assert(sampled.size()>1);
    }
}
"""
    )
    name = "Audio/TargetMatcher.cpp"
    bad = cpp.replace(
        "splitOffset * splitOffset * timbreShare", "splitOffset * splitOffset"
    )
    alt = cpp.replace(
        "splitOffset * splitOffset * timbreShare < candidates[worst].distance", "true"
    )
    build(
        "live_match",
        "Restore TargetMatcher::match for the live audio callback. Follow the header contract and supplied distance and weighted selection functions. The balanced kdTree has root 0, negative missing children and split values in standardized coordinates. Search for the closest candidateCount slices, clamped to 1..16 and available size, then use selectCandidate. Never discard a better match due to pitch weighting or repetition history. Features supply at least as many coefficients as a valid corpus, with positive standard deviations. Use fixed storage without allocating. Empty or unsupported corpora return the default result. Preserve reset behavior, chosen map position, and input RMS.",
        {
            "Audio/TargetMatcher.h": h,
            name: removed,
            "Analysis/CorpusAnalysis.h": stubs,
            "Audio/TargetAnalyser.h": ta,
        },
        {name: cpp},
        public,
        checks,
        {name: alt},
        {name: bad},
    )


def notes():
    base = "Processor/Playback/Dispatch/NoteScheduler"

    def methods(rev):
        cpp = source("SequenceTree", rev, base + ".cpp")
        body = cpp[
            cpp.index("void NoteScheduler::sendNoteOn") : cpp.index(
                "void NoteScheduler::removeNote"
            )
        ]
        return '#include "NoteScheduler.h"\n' + body.replace(
            " noexcept [[clang::nonblocking]]", " noexcept"
        ).replace(
            "const ActiveNote& note, juce::MidiBuffer",
            "ActiveNote& note, juce::MidiBuffer",
        )

    h = source("SequenceTree", "657d03d", base + ".h")
    header = (
        """#pragma once
#include <array>
#include <cstdint>
#define TRUSTED_NONBLOCKING(x) x
namespace juce {
using uint8=std::uint8_t;
using uint16=std::uint16_t;
using int32=std::int32_t;
struct MidiMessage {
    int channel,pitch,velocity;
    static MidiMessage noteOn(int ch,int p,uint8 v){return {ch,p,v};}
    static MidiMessage noteOff(int ch,int p){return {ch,p,0};}
};
struct MidiBuffer {
    std::array<MidiMessage,256> events{};
    std::array<int,256> samples{};
    int count=0;
    void addEvent(MidiMessage m,int s){ events.at(count)=m; samples.at(count++)=s; }
};
}
namespace NodeInfo {constexpr int maximumMidiPitch=127,maximumMidiChannel=16,silentMidiVelocity=0;}
enum class NoteOutput {Heard, Silent};
struct DispatchContext {juce::MidiBuffer& midiMessages; NoteOutput output=NoteOutput::Heard;};
"""
        + h[h.index("struct NoteBudget\n{") :]
        + """
struct NoteScheduler {
    NoteBudget& budget;
    enum class Sound {Audible,Silent,SilentStep};
    struct ActiveNote {
        struct MidiEvent {int pitch=60,velocity=80,midiChannel=1;} event;
        bool sent=false;
        Sound sound=Sound::Audible;
    };
    static bool isNoteSounding(const ActiveNote& n){return n.sound==Sound::Audible;}
    void sendNoteOn(ActiveNote&,const DispatchContext&,int) noexcept;
    void sendNoteOff(ActiveNote&,juce::MidiBuffer&,int) noexcept;
};
"""
    )
    common = """#include "NoteScheduler.h"
#include <cassert>
int main(){
    NoteBudget b;
    NoteScheduler s{b};
    juce::MidiBuffer m;
    DispatchContext ctx{m};
    NoteScheduler::ActiveNote a,d;
    b.soundingNotes=2;
"""
    example = (
        common
        + """
    s.sendNoteOn(a,ctx,0);
    s.sendNoteOn(d,ctx,100);
    int size=m.count;
    s.sendNoteOff(a,m,200);
    assert(m.count==size);
    s.sendNoteOff(d,m,300);
    assert(m.count==size+1 && m.events[size].velocity==0 && m.samples[size]==300);
}
"""
    )
    hidden = (
        common
        + """
    constexpr int cost=NoteBudget::bytesPerNoteEvent;
    b.sampleOffset=31;
    ctx.output=NoteOutput::Silent;
    s.sendNoteOn(a,ctx,0);
    s.sendNoteOff(a,m,1);
    assert(m.count==0 && b.blockBytes==0 && !a.sent && b.soundingNotes==2);
    ctx.output=NoteOutput::Heard;
    a.event={127,93,16}; d.event=a.event;
    s.sendNoteOn(a,ctx,2);s.sendNoteOn(a,ctx,3);
    assert(m.count==1 && m.samples[0]==33 && m.events[0].velocity==93);
    assert(a.sent && b.holders[16][127]==1 && b.blockBytes==cost);
    s.sendNoteOn(d,ctx,4);
    assert(m.count==3 && m.events[1].velocity==0 && m.events[2].velocity==93);
    assert(m.samples[1]==35 && m.samples[2]==35 && b.holders[16][127]==2 && d.sent);
    NoteScheduler::ActiveNote c=a;c.sent=false;c.event.midiChannel=1;
    ++b.soundingNotes;s.sendNoteOn(c,ctx,5);
    assert(m.count==4 && m.events[3].channel==1);
    s.sendNoteOff(d,m,6);s.sendNoteOff(d,m,7);
    assert(!d.sent && m.count==4 && b.holders[16][127]==1);
    s.sendNoteOff(a,m,8);s.sendNoteOff(c,m,9);
    assert(m.count==6 && m.events[4].channel==16 && m.events[4].pitch==127);
    assert(m.samples[4]==39 && m.events[4].velocity==0 && b.blockBytes==6*cost);
    for(int delta : {0,1}){
        b={};m={};a={};d={};
        b.soundingNotes=2;
        s.sendNoteOn(a,ctx,1);
        b.blockBytes=b.hostReserveBytes-4*cost+delta;
        int before=b.blockBytes;
        s.sendNoteOn(d,ctx,2);
        if(delta){
            assert(m.count==1 && b.blockBytes==before && b.soundingNotes==1 && b.notesDropped);
            assert(!d.sent && d.sound==NoteScheduler::Sound::Silent && b.holders[1][60]==1);
        }else{
            assert(m.count==3 && b.blockBytes==before+2*cost && !b.notesDropped);
        }
        s.sendNoteOff(d,m,3);s.sendNoteOff(a,m,4);
        assert(m.count==(delta?2:4) && m.samples[m.count-1]==4);
    }
    b={};m={};a={};b.soundingNotes=1;a.event.velocity=0;
    s.sendNoteOn(a,ctx,0);s.sendNoteOff(a,m,1);
    assert(m.count==0 && !b.notesDropped && b.soundingNotes==0 && a.sound==NoteScheduler::Sound::SilentStep);
}
"""
    )
    file = "NoteScheduler.cpp"
    fixed = methods("657d03d")
    build(
        "midi_overlap",
        "Fix notes cutting each other off during overlapping playback. The caller counts audible notes in soundingNotes before dispatch. Unsent audible notes may be replayed after a Silent traversal. Only send in Heard mode and only once per note. A muted step still becomes SilentStep and leaves the count. Retrigger an occupied channel and pitch with off then on at the same sample. Apply sampleOffset to all events. Track sent and holders, release each sent note once, and emit off only at the final release. Budget each actual event in blockBytes. Before sending anything reserve space for all events of this start plus one later off per counted sounding note. If that would exceed hostReserveBytes, make the incoming note Silent, decrement soundingNotes and flag notesDropped without disturbing existing notes. The caller handles normal expiry counts. No allocation.",
        {"NoteScheduler.h": header, file: methods("45ce31c")},
        {file: fixed},
        example,
        hidden,
        {
            file: fixed.replace(
                "if (--budget.holders[note.event.midiChannel][note.event.pitch] == 0)",
                "auto& remaining = budget.holders[note.event.midiChannel][note.event.pitch];\n    --remaining;\n    if (remaining == 0)",
            )
        },
        {
            file: fixed.replace(
                "budget.blockBytes + retriggerBytes + NoteBudget",
                "budget.blockBytes + NoteBudget",
            )
        },
    )


def slots():
    def start(rev):
        cpp = source("Kit-Cat", rev, "Audio/SlicePlayer.cpp")
        return (
            '#include "SlicePlayer.h"\n'
            + cpp[
                cpp.index("void SlicePlayer::start(") : cpp.index(
                    "void SlicePlayer::render("
                )
            ]
        )

    h = source("Kit-Cat", "c8b9375", "Audio/SlicePlayer.h")
    header = (
        """#pragma once
#include <algorithm>
#include <atomic>
#include <array>
#include <vector>
#include <cstddef>
using std::size_t;
struct CorpusAnalysis {
    struct Slice {int fileIndex;struct Span {int startSample,endSample;} sound;};
    struct Result {
        std::vector<Slice> slices;
        std::vector<std::vector<float>> fileSamples;
        double sampleRate=48000;
    };
};
struct SlicePlayer {
    enum class SlotKind {Slice,Grain};
    static constexpr int slotCount=24;
    std::atomic<double> lengthSeconds{0};
"""
        + h[h.index("    enum class SlotState") : h.index("    juce::AbstractFifo")]
        + """
    std::array<Slot,slotCount> slots{};
    void start(SlotKind kind, int sliceIndex, float gain, const CorpusAnalysis::Result& corpus, int startSample);
};
"""
    )
    common = """#include "SlicePlayer.h"
#include <cassert>
using Kind=SlicePlayer::SlotKind;
using State=SlicePlayer::SlotState;
int main(){
    CorpusAnalysis::Result c;
    c.slices={{0,{10,90}}};
    c.fileSamples={{}}; c.fileSamples[0].resize(100);
"""
    example = (
        common
        + """
    SlicePlayer p;
    for(auto& s:p.slots)s.state=State::Playing;
    p.slots[0].elapsedSamples=500;
    p.slots[3].kind=Kind::Grain;
    p.start(Kind::Grain,0,.75f,c,14);
    assert(p.slots[3].startDelay==14 && p.slots[0].elapsedSamples==500);
}
"""
    )
    hidden = (
        common
        + """
    for(auto requested:{Kind::Grain,Kind::Slice}){
        for(int seed=0;seed<80;++seed){
            SlicePlayer p;
            auto score=[&](const auto& s){
                return std::pair{s.state==State::Idle?0:s.kind==requested?1:2,
                    s.state==State::Idle?0.:(s.kind==Kind::Slice?double(s.fadeGain):-s.elapsedSamples)};
            };
            for(int i=0;i<p.slotCount;++i){
                auto& s=p.slots[i];
                s.state=seed%7==0 && i%11==2?State::Idle:(i%2?State::Playing:State::FadingOut);
                s.kind=(seed%4==0 || (seed%4>1 && (i+seed)%3==0))?Kind::Slice:Kind::Grain;
                s.elapsedSamples=(i*7+seed)%13;
                s.fadeGain=((5*i+seed)%11)/16.f;
                s.startDelay=20+i;
            }
            auto best=std::min_element(p.slots.begin(),p.slots.end(),[&](auto& a,auto& b){return score(a)<score(b);});
            p.start(requested,-1,.25f,c,2);
            for(int i=0;i<p.slotCount;++i)assert(p.slots[i].startDelay==20+i);
            if(seed%2)p.lengthSeconds=.0005;
            p.start(requested,0,.75f,c,3);
            for(int i=0;i<p.slotCount;++i)if(&p.slots[i]!=&*best)assert(p.slots[i].startDelay==20+i);
            assert(best->startDelay==3 && best->targetGain==.75f && best->kind==requested);
            assert(best->position==10 && best->state==State::Playing && best->elapsedSamples==0);
            assert(best->endPosition==(seed%2?34:90));
            assert(best->grainLength==(requested==Kind::Slice?0:best->endPosition-10));
        }
    }
}
"""
    )
    file = "SlicePlayer.cpp"
    fixed = start("2e1b94d")
    alt = (
        fixed[: fixed.index("    for (size_t index")]
        + """
    auto priority=[kind](const Slot& slot) {
        if(slot.state==SlotState::Idle)return 0;
        return slot.kind==kind?1:2;
    };
    for(size_t i=1;i<slots.size();++i){
        const auto& a=slots[i]; const auto& b=slots[chosen];
        if(priority(a)<priority(b)) chosen=i;
        else if(priority(a)==priority(b) && priority(a)>0 &&
                (a.kind==SlotKind::Slice?a.fadeGain<b.fadeGain:a.elapsedSamples>b.elapsedSamples)) chosen=i;
    }
"""
        + fixed[fixed.index("    slots[chosen] = {") :]
    )
    bad = fixed.replace("sameStanding && candidate.kind", "sameStanding && kind")
    build(
        "slot_choice",
        "Fix playback stealing the wrong voice when all slots are busy. Use the first idle slot if any, otherwise replace a voice of the requested kind in preference to the other kind. Within that pool replace the longest playing grain or the lowest fadeGain slice. Use the existing voice kind for that rule even when the requested kind is absent. Keep the lowest index on ties. Both playing and fading voices are busy. Preserve existing slice bounds, start delay, gain, grain duration and invalid-index handling. No allocation on the audio thread.",
        {"SlicePlayer.h": header, file: start("c8b9375")},
        {file: fixed},
        example,
        hidden,
        {file: alt},
        {file: bad},
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repositories", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument(
        "--repairs",
        action="store_true",
        help="Extract the separate historical playback repairs",
    )
    args = parser.parse_args()
    repos = args.repositories.resolve(strict=True)
    args.output.mkdir(mode=0o700, parents=True, exist_ok=False)
    os.chdir(args.output)
    if args.repairs:
        notes()
        slots()
    else:
        row()
        publication()
        matcher()
