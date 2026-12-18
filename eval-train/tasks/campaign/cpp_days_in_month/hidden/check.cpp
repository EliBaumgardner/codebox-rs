#include "calendar/days.h"
#include <cassert>

int main() {
    assert(days_in_month(2024, 2) == 29);
    assert(days_in_month(2023, 2) == 28);
    assert(days_in_month(1900, 2) == 28);
    assert(days_in_month(2000, 2) == 29);
    assert(days_in_month(2100, 2) == 28);
    assert(days_in_month(2400, 2) == 29);
    assert(days_in_month(2023, 1) == 31);
    assert(days_in_month(2023, 4) == 30);
    assert(days_in_month(2023, 12) == 31);
    assert(days_in_month(1900, 9) == 30);
}
