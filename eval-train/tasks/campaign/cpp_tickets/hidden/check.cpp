#include "src/tickets.h"
#include <algorithm>
#include <array>
#include <cassert>
#include <thread>

int main() {
    TicketOffice office;
    std::array<unsigned, 16000> ids{};
    std::array<std::thread, 8> threads;
    for (unsigned i = 0; i < threads.size(); ++i)
        threads[i] = std::thread([&, i] {
            for (unsigned j = i; j < ids.size(); j += threads.size())
                ids[j] = office.issue();
        });
    for (auto& t : threads) t.join();
    std::sort(ids.begin(), ids.end());
    for (unsigned i = 0; i < ids.size(); ++i) assert(ids[i] == i);
    TicketOffice fresh;
    assert(fresh.issue() == 0);
}
