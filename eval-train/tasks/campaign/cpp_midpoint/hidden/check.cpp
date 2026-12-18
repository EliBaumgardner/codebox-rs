#include "mid.h"
#include <cassert>
#include <climits>

static int expected(long long a, long long b) {
    const long long sum = a + b;
    long long half = sum / 2;
    if (sum % 2 != 0 && sum < 0) --half;
    return static_cast<int>(half);
}

int main() {
    for (int a = -40; a <= 40; ++a)
        for (int b = -40; b <= 40; ++b) assert(midpoint_floor(a, b) == expected(a, b));
    const int edge[] = {INT_MIN, INT_MIN + 1, -7, -2, -1, 0, 1, 2, 7, INT_MAX - 1, INT_MAX};
    for (int a : edge)
        for (int b : edge) assert(midpoint_floor(a, b) == expected(a, b));
}
