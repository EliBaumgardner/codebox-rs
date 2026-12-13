#pragma once
inline int limit_gain(int x) {
    if (x < 0) return 0;
    if (x > 100) return 10;
    return x;
}
