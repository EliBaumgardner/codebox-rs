#pragma once

// The position of index in a ring of size slots, counted from 0. size is at least 1.
inline int wrap(int index, int size) {
    return index % size;
}
