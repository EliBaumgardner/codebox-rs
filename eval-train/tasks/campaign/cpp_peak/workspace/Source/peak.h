#pragma once
#include <cmath>
#include <vector>
inline double peak(const double* data, unsigned n) {
    if (!n) return 0;
    std::vector<double> copy(data, data + n);
    double result = 0;
    for (auto x : copy) result = std::fmax(result, std::abs(x));
    return result;
}
