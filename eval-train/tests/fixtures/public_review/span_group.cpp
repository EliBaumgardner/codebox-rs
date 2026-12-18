#include "span_group.hpp"
int main() {
    Span s;
    s.click(7,8); s.click(7,5);
    if (!s.grouped(7,5) || !s.grouped(7,8) || s.grouped(8,6)) return 40;
    s.click(7,3); s.click(7,6);
    if (s.grouped(7,8)) return 41;
    s.click(7,1);
    if (s.grouped(7,2)) return 42;
    s.click(2,2); s.click(2,7);
    if (!s.grouped(2,4) || s.grouped(7,4)) return 43;
    s.leave();
    if (!s.grouped(2,5)) return 44;
}
