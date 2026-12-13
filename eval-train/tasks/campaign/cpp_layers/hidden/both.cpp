#include "ui/panel.h"
#include "core/rate.h"
#include "core/clock.h"
#include <cassert>
int main() { assert(panel_rate() == 48000 && frames(1) == panel_rate()); }
