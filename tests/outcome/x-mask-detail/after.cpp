#line 1 "unit.cpp"
#define P(a, b) a##b
void v(...);
int which() { return __INCLUDE_LEVEL__; }
void type() { v(P(4, 2L)); }
void value() { v(P(4, 3)); }
