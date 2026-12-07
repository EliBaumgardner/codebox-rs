#include "ring_buffer.h"
#include <cstdio>
#include <cstdlib>

#define CHECK(c) do { if (!(c)) { std::fprintf(stderr, "FAIL line %d: %s\n", __LINE__, #c); std::exit(1); } } while (0)

int main() {
    RingBuffer rb(3);
    CHECK(rb.capacity() == 3);
    CHECK(rb.push(1) && rb.push(2) && rb.push(3));
    CHECK(!rb.push(4));
    int v = 0;
    CHECK(rb.pop(v) && v == 1);
    CHECK(rb.push(4));
    CHECK(rb.pop(v) && v == 2);
    CHECK(rb.pop(v) && v == 3);
    CHECK(rb.pop(v) && v == 4);
    CHECK(!rb.pop(v));
    const RingBuffer& view = rb;
    CHECK(view.size() == 0);
    std::puts("ok");
    return 0;
}
