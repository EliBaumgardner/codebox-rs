"""Supplement the loader's original grade without exposing the check to the solver."""

from pathlib import Path
import shutil
import tempfile

from eval_suite import workers
from promotion.common import digest

CONTEXT = "b0ee6930f698e48e59c4b7f1256a8b93ee1f75dabea340a8686b61d3bbcada10"
ALIAS = "using Samples = std::vector<int>;"
# A separate translation of the same saved sources. Count elements, not backing buffers.
TRACKED = r"""
#include <atomic>
struct ObservedSample {
    static constexpr int marker = 928371;
    static inline std::atomic<int> live{0};
    int value;

    ObservedSample(int v = 0) : value(v) {
        if (value == marker) ++live;
    }
    ObservedSample(const ObservedSample &other) : ObservedSample(other.value) {}
    ObservedSample &operator=(const ObservedSample &other) {
        if (value == marker) --live;
        value = other.value;
        if (value == marker) ++live;
        return *this;
    }
    ~ObservedSample() {
        if (value == marker) --live;
    }
    operator int() const { return value; }
};
using Samples = std::vector<ObservedSample>;
"""
MIXED = r"""
#include "loader.hpp"
#include <cstdio>

int main() {
    int published = 0;
    Outcome observed;
    Loader loader([&](Outcome result) {
        ++published;
        observed = std::move(result);
    });
    auto callbacks = loader.start(2);
    callbacks[0](Samples{17, 23});
    callbacks[1](std::nullopt);
    if (!loader.poll() || published != 1 || observed.failure != 1) {
        std::puts("incorrect failure delivery");
        return 23;
    }
    if (!observed.data.empty()) {
        std::puts("samples on failure");
        return 23;
    }
    std::puts("mixed completed");
}
"""
PROBE = r"""
#include "loader.hpp"
#include <cstdio>
#include <cstdlib>

static void check(bool valid, const char *phase) {
    if (!valid) {
        std::puts(phase);
        std::exit(23);
    }
}

static Samples payload() {
    return Samples(8, ObservedSample::marker);
}

int main() {
    for (int scenario = 0; scenario < 4; ++scenario) {
        int published = 0;
        std::vector<Done> stale;
        {
            Loader loader([&](Outcome r) {
                ++published;
                if (scenario == 1) {
                    check(r.failure == -1 && r.data == payload(), "bad delivery");
                } else {
                    check(scenario == 2 && r.failure == 1 && r.data.empty(), "bad failure");
                }
            });
            stale = loader.start(scenario == 1 ? 1 : 2);
            stale[0](payload());
            check(ObservedSample::live > 0, "unobservable");
            if (scenario == 0) {
                loader.start(0);
                check(ObservedSample::live == 0, "retained on replacement");
            } else if (scenario == 1 || scenario == 2) {
                if (scenario == 2) stale[1](std::nullopt);
                check(loader.poll() && published == 1, "bad publication");
                check(ObservedSample::live == 0, "retained after poll");
            }
            if (scenario != 3) {
                stale.back()(payload());
                check(ObservedSample::live == 0, "retained stale input");
            }
        }
        check(ObservedSample::live == 0, "retained after destruction");
        stale.back()(payload());
        check(ObservedSample::live == 0, "retained after destruction");
    }
    std::puts("lifetime completed");
}
"""
FINDINGS = {
    "retained on replacement",
    "retained after poll",
    "retained stale input",
    "retained after destruction",
}


def observe(image, submission):
    """Use the pinned isolated grader. Incompatible sources cannot earn a pass."""
    if not image or not image.startswith("sha256:"):
        raise ValueError("isolated image required")
    workers.files(submission)
    context = submission / "context.hpp"
    if digest(context) != CONTEXT:
        raise ValueError("changed loader API")
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        tree = root / "public"
        tree.mkdir()
        hidden = root / "hidden"
        hidden.mkdir()
        for name in ("loader.hpp", "deliver.cpp"):
            shutil.copyfile(submission / name, tree / name)
        task = dict(
            folder=str(root),
            test_timeout_sec=40,
            test_command="g++ -std=c++20 -pthread -I. deliver.cpp lifetime.cpp -o /tmp/lifetime && /tmp/lifetime",
        )
        log = root / "result.log"
        shutil.copyfile(context, tree / "context.hpp")
        (hidden / "lifetime.cpp").write_text(MIXED)
        verdict = workers.grade(dict(image=image), task, tree, log)
        lines = log.read_text(errors="replace").splitlines()
        last = lines[-1] if lines else ""
        if verdict == "fail" and last in (
            "samples on failure",
            "incorrect failure delivery",
        ):
            return last
        if verdict != "pass" or last != "mixed completed":
            return "unresolved"
        (tree / "context.hpp").write_text(context.read_text().replace(ALIAS, TRACKED))
        (hidden / "lifetime.cpp").write_text(PROBE)
        verdict = workers.grade(dict(image=image), task, tree, log)
        lines = log.read_text(errors="replace").splitlines()
        last = lines[-1] if lines else ""
        if verdict == "pass" and last == "lifetime completed":
            return "pass"
        if verdict == "fail" and last in FINDINGS:
            return last
        return "unresolved"


def audit(image, submission):
    first = observe(image, submission)
    second = observe(image, submission)
    return first if first == second else "unresolved"
