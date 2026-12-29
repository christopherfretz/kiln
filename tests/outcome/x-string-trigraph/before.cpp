#define S2(x) #x
const char* f() { return "??= " S2(alpha); }
const char* g() { return "# " S2(alpha); }
