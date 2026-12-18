#pragma once
#include <cstddef>
#include <vector>

// Mean of the most recent `window` values pushed so far, or of all of them until `window` have arrived.
class MovingAverage {
public:
    explicit MovingAverage(std::size_t window) : values_(window) {}

    double push(double value) {
        if (count_ == values_.size())
            sum_ -= values_[next_];
        else
            ++count_;
        sum_ += value;
        values_[next_] = value;
        next_ = (next_ + 1) % values_.size();
        return sum_ / count_;
    }

private:
    std::vector<double> values_;
    std::size_t next_ = 0;
    std::size_t count_ = 0;
    double sum_ = 0;
};
