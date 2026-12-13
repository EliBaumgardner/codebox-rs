#pragma once
#include <atomic>

class TicketOffice {
    std::atomic<unsigned> next{0};
public:
    unsigned issue() {
        return next.load();
    }
};
