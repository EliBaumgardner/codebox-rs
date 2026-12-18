#pragma once
#include <vector>

// A closed range of ints: both ends belong to it, and first <= last.
struct Interval {
    int first;
    int last;
};

inline bool operator==(const Interval& a, const Interval& b) {
    return a.first == b.first && a.last == b.last;
}

// The input merged and put in ascending order. Intervals that overlap or share an end point
// become one. Intervals with a gap between them, such as [1,2] and [3,4], stay separate.
// The input may be in any order.
std::vector<Interval> merge(std::vector<Interval> intervals);
