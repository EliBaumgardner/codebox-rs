#include "average.h"
#include <cassert>
#include <cmath>

static bool near(double a, double b) { return std::fabs(a - b) < 1e-9; }

int main() {
    MovingAverage three(3);
    assert(near(three.push(3), 3));
    assert(near(three.push(6), 4.5));
    assert(near(three.push(9), 6));
    assert(near(three.push(12), 9));
    assert(near(three.push(0), 7));
    assert(near(three.push(0), 4));
    assert(near(three.push(0), 0));

    MovingAverage one(1);
    assert(near(one.push(5), 5));
    assert(near(one.push(-2), -2));

    MovingAverage four(4);
    for (int i = 1; i <= 100; ++i) {
        const double mean = four.push(i);
        if (i >= 4) assert(near(mean, i - 1.5));
    }

    MovingAverage two(2);
    assert(near(two.push(-1), -1));
    assert(near(two.push(-3), -2));
    assert(near(two.push(8), 2.5));
}
