#include "friend-template-default-arg.h"

int from_clang() { return ft(1, S{}) + fr(1, R<int>{}); }
