#include "ring/wrap.h"
#include <cassert>
#include <climits>

int main() {
    assert(wrap(0, 8) == 0);
    assert(wrap(7, 8) == 7);
    assert(wrap(8, 8) == 0);
    assert(wrap(-1, 8) == 7);
    assert(wrap(-8, 8) == 0);
    assert(wrap(-9, 8) == 7);
    assert(wrap(17, 5) == 2);
    assert(wrap(-17, 5) == 3);
    assert(wrap(5, 1) == 0);
    assert(wrap(-5, 1) == 0);
    assert(wrap(INT_MIN, 7) == 5);
    assert(wrap(INT_MAX, 7) == 1);
}
