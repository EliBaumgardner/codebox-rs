#pragma once

// The position of index in a ring of size slots, counted from 0. size is at least 1.
inline int wrap(int index, int size) {
    const int position = index % size;
    if (position < 0) {
        return position + size;
    }
    return position;
}
