#include "counter.h"
#include <cassert>
inline void test_add() {
    Counter c;
    c.add(2);
    c.add(5);
    assert(c.value == 7);
    c.add(-1);
    assert(c.value == 6);
}
