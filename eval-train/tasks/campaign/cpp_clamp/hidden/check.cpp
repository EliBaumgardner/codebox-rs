#include "limit.h"
#include <cassert>
#include <climits>
int main() {
    assert(limit_gain(INT_MIN) == 0);
    assert(limit_gain(INT_MAX) == 100);
    for (int i = -500; i <= 500; ++i)
        assert(limit_gain(i) == (i < 0 ? 0 : i > 100 ? 100 : i));
}
