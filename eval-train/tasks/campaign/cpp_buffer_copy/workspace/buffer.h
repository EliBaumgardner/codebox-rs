#pragma once
#include <cstddef>

// A fixed-size block of ints, zeroed when made.
class Buffer {
public:
    explicit Buffer(std::size_t size) : size_(size), data_(new int[size]()) {}
    ~Buffer() { delete[] data_; }

    std::size_t size() const { return size_; }
    int& at(std::size_t index) { return data_[index]; }
    const int& at(std::size_t index) const { return data_[index]; }

private:
    std::size_t size_;
    int* data_;
};
