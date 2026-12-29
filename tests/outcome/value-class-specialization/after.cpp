template <class T> struct W { unsigned x; T y; };
template <W<int> V> int f() { return 1; }
int g() { return f<W<int>{1, 2}>(); }
