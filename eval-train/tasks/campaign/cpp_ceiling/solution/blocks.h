#pragma once
#include <cstddef>

inline std::size_t ceil_blocks(std::size_t bytes, std::size_t block) {
    return bytes / block + (bytes % block != 0);
}
