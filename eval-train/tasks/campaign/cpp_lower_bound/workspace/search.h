#pragma once
#include <cstddef>

// Index of the first element that is not less than key, or count when every element is less.
// data holds count ints in ascending order.
inline std::size_t first_not_less(const int* data, std::size_t count, int key) {
    std::size_t low = 0;
    std::size_t high = count;
    while (low < high) {
        const std::size_t middle = low + (high - low) / 2;
        if (data[middle] <= key)
            low = middle + 1;
        else
            high = middle;
    }
    return low;
}
