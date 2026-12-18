#pragma once

// Mean of two ints, rounded toward negative infinity.
inline int midpoint_floor(int a, int b) {
    const long long sum = static_cast<long long>(a) + b;
    return static_cast<int>(sum >= 0 ? sum / 2 : -((-sum + 1) / 2));
}
