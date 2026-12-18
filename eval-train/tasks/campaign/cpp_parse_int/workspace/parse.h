#pragma once
#include <string_view>

// Reads a decimal int such as "42" or "-7". Returns false and leaves out alone when text is not one.
inline bool parse_int(std::string_view text, int& out) {
    int sign = 1;
    if (!text.empty() && text[0] == '-') {
        sign = -1;
        text.remove_prefix(1);
    }
    int value = 0;
    for (char c : text) {
        if (c < '0' || c > '9') return false;
        value = value * 10 + (c - '0');
    }
    out = sign * value;
    return true;
}
