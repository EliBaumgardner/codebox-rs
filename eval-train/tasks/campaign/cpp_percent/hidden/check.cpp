#include "stats/percent.h"
#include <cassert>

int main() {
    assert(percent(0, 0) == 0);
    assert(percent(5, 0) == 0);
    assert(percent(0, 10) == 0);
    assert(percent(10, 10) == 100);
    assert(percent(1, 8) == 13);
    assert(percent(1, 3) == 33);
    assert(percent(2, 3) == 67);
    assert(percent(1, 200) == 1);
    assert(percent(1, 201) == 0);
    assert(percent(3, 2) == 150);
    assert(percent(999, 1000) == 100);
    assert(percent(994, 1000) == 99);
}
