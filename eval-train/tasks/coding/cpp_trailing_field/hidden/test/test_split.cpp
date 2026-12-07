#include "csv_split.h"
#include <cstdio>
#include <cstdlib>

#define CHECK(c) do { if (!(c)) { std::fprintf(stderr, "FAIL line %d: %s\n", __LINE__, #c); std::exit(1); } } while (0)

using V = std::vector<std::string>;

int main() {
    CHECK(split_fields("a,b,c", ',') == (V{"a", "b", "c"}));
    CHECK(split_fields("a,b,", ',') == (V{"a", "b", ""}));
    CHECK(split_fields(",", ',') == (V{"", ""}));
    CHECK(split_fields("", ',') == (V{""}));
    CHECK(split_fields("x;;y", ';') == (V{"x", "", "y"}));
    std::puts("ok");
    return 0;
}
