#include <cassert>
#include <cstdlib>
#include <new>
#include <limits>

static unsigned allocations;
void* operator new(std::size_t n) {
    ++allocations;
    if (auto p = std::malloc(n ? n : 1)) return p;
    throw std::bad_alloc();
}
void operator delete(void* p) noexcept { std::free(p); }
void operator delete(void* p, std::size_t) noexcept { std::free(p); }
#include "Source/peak.h"
int main() {
    const double data[] = {-1.5, 0., 2., -7., 6.};
    auto before = allocations;
    assert(peak(nullptr, 0) == 0);
    assert(peak(data, 1) == 1.5);
    assert(peak(data, 3) == 2.);
    assert(peak(data, 5) == 7.);
    constexpr double inf = std::numeric_limits<double>::infinity();
    constexpr double nan = std::numeric_limits<double>::quiet_NaN();
    const double mixed[] = {-1., -inf, 3., nan, inf, -7.5};
    assert(peak(mixed, 6) == 7.5);
    assert(peak(mixed, 5) == 3.);
    assert(allocations == before);
}
