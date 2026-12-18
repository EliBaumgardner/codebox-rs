#pragma once
#include <algorithm>
#include <cstddef>
#include <utility>

// A fixed-size block of ints, zeroed when made.
class Buffer {
public:
    explicit Buffer(std::size_t size) : size_(size), data_(new int[size]()) {}
    Buffer(const Buffer& other) : size_(other.size_), data_(new int[other.size_]) {
        std::copy(other.data_, other.data_ + size_, data_);
    }
    Buffer& operator=(const Buffer& other) {
        Buffer copy(other);
        std::swap(size_, copy.size_);
        std::swap(data_, copy.data_);
        return *this;
    }
    ~Buffer() { delete[] data_; }

    std::size_t size() const { return size_; }
    int& at(std::size_t index) { return data_[index]; }
    const int& at(std::size_t index) const { return data_[index]; }

private:
    std::size_t size_;
    int* data_;
};
