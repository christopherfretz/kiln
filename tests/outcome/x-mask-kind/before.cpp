#line 1 "unit.cpp"
int line() { return __LINE__; }
const char* file() { return __FILE__; }
const char* builtin() { return __builtin_FILE(); }
int column() { return __builtin_LINE(); }
