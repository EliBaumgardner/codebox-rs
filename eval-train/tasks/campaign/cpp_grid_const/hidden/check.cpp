#include "grid.h"
#include <cassert>
#include <type_traits>
#include <utility>

long total(const Grid& grid);

template <class G, class = void>
struct writable : std::false_type {};
template <class G>
struct writable<G, std::void_t<decltype(std::declval<G&>().at(0, 0) = 1)>> : std::true_type {};

static_assert(writable<Grid>::value, "a non-const Grid must stay writable through at");
static_assert(!writable<const Grid>::value, "a const Grid must not be writable through at");

int main() {
    Grid grid(2, 3);
    assert(grid.rows() == 2 && grid.columns() == 3);
    grid.at(0, 0) = 4;
    grid.at(1, 2) = 5;
    const Grid& view = grid;
    assert(view.rows() == 2 && view.columns() == 3);
    assert(view.at(0, 0) == 4 && view.at(1, 2) == 5 && view.at(0, 1) == 0);
    assert(total(view) == 9);
    const Grid empty(0, 0);
    assert(empty.rows() == 0 && total(empty) == 0);
}
