#include "core/clock.h"
#include <cassert>
int main() {
    assert(frames(0) == 0);
    assert(frames(10) == 480000);
}
