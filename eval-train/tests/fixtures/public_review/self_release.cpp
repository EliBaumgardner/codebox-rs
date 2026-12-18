#include "frame_clock.hpp"
#include <memory>

int main() {
    Display d;
    FrameClock clock(d);
    Lease subscription;
    bool completed = false;
    bool expired_during_call = false;
    int calls = 0;
    subscription = clock.subscribe(
        [&, owner = std::make_shared<int>(31)] {
            // Local copies remain valid even if reset destroys the stored closure.
            std::weak_ptr<int> observed = owner;
            auto *result = &expired_during_call;
            auto *finished = &completed;
            auto *lease = &subscription;
            ++calls;
            lease->reset();
            *result = observed.expired();
            *finished = true;
        });
    clock.advance();
    clock.advance();
    if (!completed || calls != 1) return 40;
    if (expired_during_call) return 41;
    if (d.opens != 1 || d.closes != 1) return 42;
}
