#line 1 "unit.cpp"

int stored() { constexpr int line = __LINE__; return line; }
int used() { return __LINE__; }
int level() { return __INCLUDE_LEVEL__; }
const char* file() { return __FILE__; }
