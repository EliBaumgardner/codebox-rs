#pragma once
#include <string_view>

// Whether text ends with suffix.
inline bool ends_with(std::string_view text, std::string_view suffix) {
    if (suffix.size() > text.size()) {
        return false;
    }
    return text.substr(text.size() - suffix.size()) == suffix;
}
