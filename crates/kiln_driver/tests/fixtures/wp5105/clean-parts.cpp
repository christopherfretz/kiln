// Recompile the same written parts with fully known choices. The adjacent
// missed declaration still changes, so a leaking holder would charge them.
#define CLEAN_PARTS
#include "parts.cpp"
