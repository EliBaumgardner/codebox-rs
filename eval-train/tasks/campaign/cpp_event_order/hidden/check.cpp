#include "events.h"
#include <cassert>
#include <string>
#include <vector>

static std::vector<std::string> drain(EventQueue& queue) {
    std::vector<std::string> names;
    while (!queue.empty()) names.push_back(queue.next());
    return names;
}

int main() {
    EventQueue q;
    q.add(30, "c");
    q.add(10, "a");
    q.add(20, "b");
    assert(drain(q) == (std::vector<std::string>{"a", "b", "c"}));

    EventQueue ties;
    std::vector<std::string> expected;
    for (int i = 0; i < 200; ++i) {
        ties.add(5, "five-" + std::to_string(i));
        ties.add(1, "one-" + std::to_string(i));
    }
    for (int i = 0; i < 200; ++i) expected.push_back("one-" + std::to_string(i));
    for (int i = 0; i < 200; ++i) expected.push_back("five-" + std::to_string(i));
    assert(drain(ties) == expected);

    EventQueue mixed;
    mixed.add(2, "x1");
    mixed.add(-1, "w");
    mixed.add(2, "x2");
    assert(mixed.next() == "w");
    mixed.add(2, "x3");
    mixed.add(0, "v");
    assert(drain(mixed) == (std::vector<std::string>{"v", "x1", "x2", "x3"}));
    assert(mixed.empty());
}
