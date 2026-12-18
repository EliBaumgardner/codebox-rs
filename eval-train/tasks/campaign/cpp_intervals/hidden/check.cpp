#include "src/intervals.h"
#include <cassert>
#include <climits>

using List = std::vector<Interval>;

int main() {
    assert(merge(List{}) == List{});
    assert(merge(List{{1, 2}}) == (List{{1, 2}}));
    assert(merge(List{{1, 3}, {2, 5}}) == (List{{1, 5}}));
    assert(merge(List{{1, 3}, {3, 5}}) == (List{{1, 5}}));
    assert(merge(List{{1, 2}, {3, 4}}) == (List{{1, 2}, {3, 4}}));
    assert(merge(List{{1, 10}, {2, 3}, {4, 5}}) == (List{{1, 10}}));
    assert(merge(List{{8, 9}, {1, 3}, {2, 6}}) == (List{{1, 6}, {8, 9}}));
    assert(merge(List{{5, 5}, {5, 5}, {1, 1}}) == (List{{1, 1}, {5, 5}}));
    assert(merge(List{{2, 3}, {1, 9}}) == (List{{1, 9}}));
    assert(merge(List{{1, 4}, {0, 0}, {6, 8}, {0, 1}, {7, 7}, {-3, -2}}) ==
           (List{{-3, -2}, {0, 4}, {6, 8}}));
    assert(merge(List{{INT_MIN, -1}, {INT_MAX, INT_MAX}, {-1, INT_MAX - 1}}) ==
           (List{{INT_MIN, INT_MAX - 1}, {INT_MAX, INT_MAX}}));
}
