#include "intervals.h"

#include <algorithm>

std::vector<Interval> merge(std::vector<Interval> intervals) {
    std::sort(intervals.begin(), intervals.end(),
              [](const Interval& a, const Interval& b) { return a.first < b.first; });
    std::vector<Interval> merged;
    for (const Interval& next : intervals) {
        if (!merged.empty() && next.first <= merged.back().last)
            merged.back().last = std::max(merged.back().last, next.last);
        else
            merged.push_back(next);
    }
    return merged;
}
