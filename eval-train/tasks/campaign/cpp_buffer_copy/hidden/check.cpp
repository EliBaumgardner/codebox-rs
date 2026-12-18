#include "buffer.h"
#include <cassert>

int main() {
    Buffer a(3);
    a.at(0) = 1;
    a.at(1) = 2;
    a.at(2) = 3;
    Buffer b(a);
    assert(b.size() == 3 && b.at(0) == 1 && b.at(2) == 3);
    b.at(0) = 10;
    assert(a.at(0) == 1);
    assert(&a.at(0) != &b.at(0));

    Buffer c(5);
    c.at(4) = 9;
    c = a;
    assert(c.size() == 3 && c.at(1) == 2);
    c.at(1) = 20;
    assert(a.at(1) == 2);

    Buffer& same = c;
    c = same;
    assert(c.size() == 3 && c.at(0) == 1 && c.at(1) == 20 && c.at(2) == 3);

    Buffer d(1);
    d = c;
    assert(d.size() == 3 && d.at(1) == 20);
    d.at(2) = 30;
    assert(c.at(2) == 3 && a.at(2) == 3);

    const Buffer e(a);
    assert(e.at(0) == 1 && e.size() == 3);
    Buffer empty(0);
    Buffer f(empty);
    f = empty;
    assert(f.size() == 0);
    a = empty;
    assert(a.size() == 0);
}
