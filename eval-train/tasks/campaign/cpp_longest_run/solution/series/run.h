#pragma once
#include <cstddef>
#include <vector>

// The length of the longest run of equal neighbouring values.
inline std::size_t longest_run(const std::vector<int>& values) {
    if (values.empty()) {
        return 0;
    }
    std::size_t longest = 0;
    std::size_t current = 1;
    for (std::size_t i = 1; i < values.size(); ++i) {
        if (values[i] == values[i - 1]) {
            ++current;
        } else {
            if (current > longest) {
                longest = current;
            }
            current = 1;
        }
    }
    if (current > longest) {
        longest = current;
    }
    return longest;
}
