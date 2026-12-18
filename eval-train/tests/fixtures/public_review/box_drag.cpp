#include "box_drag.hpp"
int main() {
    Canvas c{{{3,{2,4}},{4,{6,2}},{8,{9,10}}}};
    c.selection = {8};
    c.down({7,5},true,true);
    c.move({1,3},false);
    if (c.preview != Ids{3} || c.selection != Ids{8}) return 40;
    c.up({2,2},false);
    if (c.selection != Ids{3,4}) return 41;
    c.down({4,1},true,true);
    c.move({11,12},true);
    c.cancel();
    c.up({11,12},true);
    if (c.selection != Ids{3,4}) return 42;
    c.down({0,0},false,true);
    c.up({10,10},true);
    if (c.selection != Ids{3,4}) return 43;
}
