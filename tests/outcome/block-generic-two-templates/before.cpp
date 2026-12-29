template<class C> int one(C c) { return c(1); }
template<class C> long two(C c) { return c(1L); }
long f() { auto l = [](auto x) { return x + 1; }; return one(l) + two(l); }
