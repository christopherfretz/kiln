#line 1 "unit.cpp"
__attribute__((error("no"))) void bad();
__attribute__((warning("no"))) void odd();
void good(int);
struct S { __attribute__((error("no"))) void m(); __attribute__((error("no"))) int operator+(int); };
struct C { __attribute__((error("no"))) C(int); };
constexpr void (*constant)() = bad;
void first() { bad(); }



void error() { bad(); }
void warning() { odd(); }
void member(S& s) { s.m(); }
int operation(S& s) { return s + 1; }
void pointer(void (*p)()) { p(); }
void through_constant() { constant(); }
void known() { good(1); }
void changed() { good(2); }
void constructor() { C c(1); }
