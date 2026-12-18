#include "parse.h"
#include <cassert>
#include <climits>
#include <string>

static void good(std::string_view text, int expected) {
    int out = 12345;
    assert(parse_int(text, out));
    assert(out == expected);
}

static void bad(std::string_view text) {
    int out = 12345;
    assert(!parse_int(text, out));
    assert(out == 12345);
}

int main() {
    good("0", 0);
    good("-0", 0);
    good("7", 7);
    good("-7", -7);
    good("007", 7);
    good("2147483647", INT_MAX);
    good("-2147483648", INT_MIN);
    good("0000000000000000000042", 42);
    bad("");
    bad("-");
    bad("+5");
    bad("--5");
    bad("5-");
    bad("12a");
    bad(" 12");
    bad("12 ");
    bad("1.0");
    bad("2147483648");
    bad("-2147483649");
    bad("99999999999");
    bad("-99999999999");
    bad("4294967297");
    bad("18446744073709551616");
    const std::string digits = "123456";
    good(std::string_view(digits).substr(1, 3), 234);
}
