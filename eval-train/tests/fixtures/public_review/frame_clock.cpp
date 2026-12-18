#include "frame_clock.hpp"
#include <vector>
int main() {
    Display source;
    FrameClock clock(source);
    std::vector<int> seen;
    auto first = clock.subscribe([&seen, tick = 10]() mutable {
        seen.push_back(++tick);
    });
    auto second = first;
    first.reset();
    clock.advance();
    clock.advance();
    if (seen != std::vector<int>{11,12}) return 40;
    second.reset();
    if (source.opens != 1 || source.closes != 1) return 41;
}
