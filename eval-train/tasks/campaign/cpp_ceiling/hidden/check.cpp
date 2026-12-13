#include "blocks.h"
#include <cassert>
#include <limits>

int main() {
    const auto max = std::numeric_limits<std::size_t>::max();
    assert(ceil_blocks(0, 4) == 0);
    assert(ceil_blocks(1, 4) == 1);
    assert(ceil_blocks(12, 4) == 3);
    assert(ceil_blocks(max, 2) == max / 2 + 1);
    assert(ceil_blocks(max, max) == 1);
    assert(ceil_blocks(max, 1) == max);
}
