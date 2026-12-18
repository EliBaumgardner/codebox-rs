#include "grid.h"

// Sum of every cell. Does not build yet: Grid cannot be read through a const reference.
long total(const Grid& grid) {
    long sum = 0;
    for (std::size_t row = 0; row < grid.rows(); ++row)
        for (std::size_t column = 0; column < grid.columns(); ++column)
            sum += grid.at(row, column);
    return sum;
}
