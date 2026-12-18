#pragma once

// part as a whole-number percentage of whole. Both are zero or more.
inline int percent(long part, long whole) {
    if (whole == 0) {
        return 0;
    }
    return static_cast<int>((part * 200 + whole) / (whole * 2));
}
