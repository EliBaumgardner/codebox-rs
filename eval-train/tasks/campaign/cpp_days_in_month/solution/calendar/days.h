#pragma once

// The number of days in a month of the Gregorian calendar. month is 1 to 12.
inline int days_in_month(int year, int month) {
    if (month == 2) {
        const bool leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        return leap ? 29 : 28;
    }
    if (month == 4 || month == 6 || month == 9 || month == 11) {
        return 30;
    }
    return 31;
}
