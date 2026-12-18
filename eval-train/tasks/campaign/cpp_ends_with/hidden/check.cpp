#include "text/suffix.h"
#include <cassert>

int main() {
    assert(ends_with("report.txt", ".txt"));
    assert(!ends_with("report.txt", ".md"));
    assert(!ends_with("a", "abc"));
    assert(!ends_with("", "x"));
    assert(ends_with("", ""));
    assert(ends_with("abc", ""));
    assert(ends_with("abc", "abc"));
    assert(!ends_with("abc", "xabc"));
    assert(!ends_with("abcabc", "ab"));
}
