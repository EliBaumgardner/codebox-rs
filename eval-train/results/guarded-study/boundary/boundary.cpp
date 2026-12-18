#include "unit.hpp"
int main(){auto r=toggle({{4,6}},1,4);for(auto p:r)std::printf("[%d,%d) ",p.first,p.second);std::puts("");}
