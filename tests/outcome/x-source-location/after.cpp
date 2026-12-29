int where(int line = __builtin_LINE());
const char* in(const char* f = __builtin_FUNCTION());

int use() { return where(); }
int other() { return where(); }
const char* name() { return in(); }
