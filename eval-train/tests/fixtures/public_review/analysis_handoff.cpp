#include "loader.hpp"
int main() {
    std::vector<Outcome> out;
    Loader loader([&](Outcome value) { out.push_back(value); });
    auto run = loader.start(4);
    run[2](std::nullopt);
    run[0](Samples{12,18});
    run[1](std::nullopt);
    run[1](Samples{5});
    if (loader.poll() || !out.empty()) return 40;
    run[3](Samples{77});
    if (!loader.poll() || out.size()!=1 || out.front().failure!=1) return 41;
    if (!out.front().data.empty()) return 42;
    if (loader.poll()) return 43;
}
