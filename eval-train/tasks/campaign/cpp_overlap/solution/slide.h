#pragma once
#include <cstddef>
#include <cstring>

inline void slide(int* dst, const int* src, std::size_t count) {
    if (count) std::memmove(dst, src, count * sizeof(*src));
}
