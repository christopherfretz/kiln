struct S { decltype([](int){}) l{}; int y = 0; };
template <int S::*P> int f() { return 1; }
int g() { return f<&S::y>(); }
