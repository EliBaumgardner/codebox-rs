#pragma once
#include <cstddef>
#include <vector>

class RingBuffer {
public:
    explicit RingBuffer(std::size_t capacity);
    bool push(int value);
    bool pop(int& out);
    std::size_t size() const;
    std::size_t capacity() const;

private:
    std::vector<int> data_;
    std::size_t head_ = 0;
    std::size_t count_ = 0;
};
