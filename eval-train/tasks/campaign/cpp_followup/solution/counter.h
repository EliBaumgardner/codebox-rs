#pragma once
struct Counter {
    int value = 0;
    void add(int amount) { value += amount; }
    void reset() { value = 0; }
};
