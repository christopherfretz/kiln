#pragma once
#define ONE_SEEN 1
#ifdef CFG
int cfg_on;
#endif
#include "x.h"
#if __has_include("probe.h")
#define HAVE_PROBE 1
#endif
int one = __COUNTER__;
