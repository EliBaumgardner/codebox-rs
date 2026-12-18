#include "figure_chain.hpp"
int main() {
    Figure a{{4,2,6,8}};
    a.choose(2);
    a.erase(0);
    if (a.steps != Lengths{6,6,8} || a.host != 1) return 40;
    a.choose(1);
    if (a.host != -1) return 41;
    a.choose(-2);
    a.erase(19);
    if (a.host != -1 || a.steps != Lengths{6,6,8}) return 42;
    a.choose(0);
    a.erase(2);
    a.erase(1);
    if (a.host != 0 || a.steps != Lengths{20}) return 43;
    a.erase(0);
    if (!a.steps.empty() || a.host != -1) return 44;
}
