#line 1 "unit.cpp"
int line() { return 1; }
const char* file() { return "unit.cpp"; }
const char* builtin() { return __builtin_FILE_NAME(); }
int column() { return __builtin_COLUMN(); }
