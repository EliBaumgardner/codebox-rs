#include "search.h"
#include <algorithm>
#include <cassert>
#include <vector>

static void check(const std::vector<int>& data) {
    for (int key = -3; key <= 12; ++key) {
        const auto expected = static_cast<std::size_t>(
            std::lower_bound(data.begin(), data.end(), key) - data.begin());
        assert(first_not_less(data.data(), data.size(), key) == expected);
    }
}

int main() {
    assert(first_not_less(nullptr, 0, 5) == 0);
    check({});
    check({4});
    check({1, 3, 5, 7, 9});
    check({2, 2, 2});
    check({0, 1, 1, 1, 1, 4, 4, 8, 8, 8, 8, 8, 10});
    check({-2, -2, 0, 0, 0, 0, 0, 0, 11});
}
