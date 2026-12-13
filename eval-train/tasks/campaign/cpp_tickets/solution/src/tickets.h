#pragma once
#include <atomic>

class TicketOffice {
    std::atomic<unsigned> next{0};
public:
    unsigned issue() {
        return next.fetch_add(1, std::memory_order_relaxed);
    }
};
