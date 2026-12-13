#pragma once
#include <cstddef>

inline void slide(int* dst, const int* src, std::size_t count) {
    for (std::size_t i = 0; i < count; ++i) dst[i] = src[i];
}
