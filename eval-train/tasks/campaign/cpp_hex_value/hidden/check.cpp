#include "codec/hex.h"
#include <cassert>

int main() {
    assert(hex_value('0') == 0);
    assert(hex_value('9') == 9);
    assert(hex_value('A') == 10);
    assert(hex_value('F') == 15);
    assert(hex_value('a') == 10);
    assert(hex_value('f') == 15);
    assert(hex_value('G') == -1);
    assert(hex_value('g') == -1);
    assert(hex_value('Z') == -1);
    assert(hex_value(' ') == -1);
    assert(hex_value('/') == -1);
    assert(hex_value(':') == -1);
    assert(hex_value('@') == -1);
    assert(hex_value('`') == -1);
}
