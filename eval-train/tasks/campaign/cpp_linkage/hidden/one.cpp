#include "units.h"
using Scale = int (*)(int);
Scale exported() { return &scale; }
