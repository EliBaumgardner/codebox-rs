#include "units.h"
#include <cassert>
using Scale = int (*)(int);
Scale exported();
int main() {
    assert(exported() == &scale);
    for (int x = -100; x <= 100; ++x) assert(scale(x) == 3 * x);
}
