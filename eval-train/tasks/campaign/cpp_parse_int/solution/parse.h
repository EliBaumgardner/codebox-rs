#pragma once
#include <climits>
#include <string_view>

// Reads a decimal int such as "42" or "-7". Returns false and leaves out alone when text is not one.
inline bool parse_int(std::string_view text, int& out) {
    const bool negative = !text.empty() && text[0] == '-';
    if (negative) text.remove_prefix(1);
    if (text.empty()) return false;
    const long long limit = negative ? -static_cast<long long>(INT_MIN) : INT_MAX;
    long long value = 0;
    for (char c : text) {
        if (c < '0' || c > '9') return false;
        value = value * 10 + (c - '0');
        if (value > limit) return false;
    }
    out = static_cast<int>(negative ? -value : value);
    return true;
}
