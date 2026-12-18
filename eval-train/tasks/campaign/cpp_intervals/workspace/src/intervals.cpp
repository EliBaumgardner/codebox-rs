#include "intervals.h"

std::vector<Interval> merge(std::vector<Interval> intervals) {
    std::vector<Interval> merged;
    for (const Interval& next : intervals) {
        if (!merged.empty() && next.first < merged.back().last)
            merged.back().last = next.last;
        else
            merged.push_back(next);
    }
    return merged;
}
