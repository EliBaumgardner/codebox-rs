#include "series/run.h"
#include <cassert>

int main() {
    assert(longest_run({}) == 0);
    assert(longest_run({4}) == 1);
    assert(longest_run({1, 1, 2, 2, 2}) == 3);
    assert(longest_run({2, 2, 2, 1}) == 3);
    assert(longest_run({1, 2, 3}) == 1);
    assert(longest_run({5, 5}) == 2);
    assert(longest_run({1, 1, 2, 1, 1, 1, 3, 3}) == 3);
    assert(longest_run({7, 7, 7, 7}) == 4);
}
