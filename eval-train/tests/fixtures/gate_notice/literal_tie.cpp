#include "chunk_codec.hpp"
#include <iostream>

int main() {
    const Bytes sample{1, 2, 2, 2, 3};
    const Bytes actual = encode(sample);
    for (auto byte : actual) {
        std::cout << static_cast<int>(byte) << " ";
    }
    std::cout << std::endl;
    if (actual != Bytes{4, 1, 2, 2, 2, 3}) {
        return 1;
    }
    return 0;
}
