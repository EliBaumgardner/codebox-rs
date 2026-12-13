#pragma once
#include <cmath>
inline double peak(const double* data, unsigned n) {
    double result = 0;
    for (unsigned i = 0; i < n; ++i)
        if (std::isfinite(data[i])) result = std::fmax(result, std::abs(data[i]));
    return result;
}
