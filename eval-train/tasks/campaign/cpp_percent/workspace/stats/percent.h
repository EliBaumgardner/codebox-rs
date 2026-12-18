#pragma once

// part as a whole-number percentage of whole. Both are zero or more.
inline int percent(long part, long whole) {
    return static_cast<int>(part * 100 / whole);
}
