#pragma once
#include <cstddef>
#include <vector>

// A rows-by-columns table of ints, zeroed when made.
class Grid {
public:
    Grid(std::size_t rows, std::size_t columns) : columns_(columns), cells_(rows * columns) {}

    std::size_t rows() const { return columns_ ? cells_.size() / columns_ : 0; }
    std::size_t columns() const { return columns_; }
    int& at(std::size_t row, std::size_t column) { return cells_[row * columns_ + column]; }
    const int& at(std::size_t row, std::size_t column) const { return cells_[row * columns_ + column]; }

private:
    std::size_t columns_;
    std::vector<int> cells_;
};
