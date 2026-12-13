#include "first.h"
int main() {
    test_add();
    Counter c;
    c.add(-2);
    c.reset();
    assert(c.value == 0);
    c.add(4);
    assert(c.value == 4);
}
