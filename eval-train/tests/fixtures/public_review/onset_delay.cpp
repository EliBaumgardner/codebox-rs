#include "onset_delay.hpp"
int main() {
    Matcher m;
    int x[]={0,-3,2,1,0,8,9,0,0,0,0,0};
    m.process(x,x,2); m.process(x+2,x+2,0);
    m.process(x+2,x+2,5); m.process(x+7,x+7,5);
    for(int i=0;i<12;++i) {
        int expected = 0;
        if (i==5) expected=-3;
        if (i==9) expected=8;
        if (x[i]!=expected) return 40;
    }
    int y[]={9,0,0,0,0,0,0};
    m.process(y,y,1); m.reset(); m.process(y+1,y+1,6);
    for(int i=1;i<7;++i) if (y[i]) return 41;
}
