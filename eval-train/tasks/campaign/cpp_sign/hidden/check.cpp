#include "sign.h"
#include <cassert>
#include <climits>
int main() {
    assert(signum(INT_MIN) == -1 && signum(INT_MAX) == 1);
    for (int n = -500; n <= 500; ++n) assert(signum(n) == (n > 0) - (n < 0));
}
