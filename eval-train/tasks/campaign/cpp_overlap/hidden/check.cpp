#include "slide.h"
#include <array>
#include <cassert>

int main() {
    std::array<int, 5> a{1, 2, 3, 4, 5};
    slide(a.data()+1, a.data(), 4);
    assert((a == std::array<int, 5>{1, 1, 2, 3, 4}));
    slide(a.data(), a.data()+1, 4);
    assert((a == std::array<int, 5>{1, 2, 3, 4, 4}));
    slide(a.data(), a.data(), 5);
    slide(a.data()+1, a.data(), 0);
    assert((a == std::array<int, 5>{1, 2, 3, 4, 4}));
}
