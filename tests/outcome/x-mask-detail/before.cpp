#line 1 "unit.cpp"
#define P(a, b) a##b
void v(...);
int which() { return __LINE__; }
void type() { v(P(4, 2)); }
void value() { v(P(4, 2)); }
