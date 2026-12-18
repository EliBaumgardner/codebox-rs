#include "src/split.h"
#include <cassert>

using Fields = std::vector<std::string>;

int main() {
    assert(split("a,b,c", ',') == (Fields{"a", "b", "c"}));
    assert(split("a,b,", ',') == (Fields{"a", "b", ""}));
    assert(split(",a", ',') == (Fields{"", "a"}));
    assert(split("", ',') == (Fields{""}));
    assert(split(",", ',') == (Fields{"", ""}));
    assert(split("a,,b", ',') == (Fields{"a", "", "b"}));
    assert(split("one field", ',') == (Fields{"one field"}));
    assert(split("x;y", ';') == (Fields{"x", "y"}));
    assert(split("k=v=", '=') == (Fields{"k", "v", ""}));
}
