#include "text/trim.h"
#include <cassert>
#include <string>

int main() {
    assert(trim("").empty());
    assert(trim(" \t\r\n ").empty());
    assert(trim(" ").empty());
    assert(trim("x") == "x");
    assert(trim("  a b\t") == "a b");
    assert(trim("\nword") == "word");
    assert(trim("word\r\n") == "word");
    const std::string owner = "  keep me  ";
    const std::string_view view = trim(owner);
    assert(view == "keep me");
    assert(view.data() == owner.data() + 2);
    const std::string_view inner = "\tq\t";
    assert(trim(inner).data() == inner.data() + 1);
}
