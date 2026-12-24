namespace n { struct A { template<class U> friend void f(U, A); }; }
template<> void n::f(int, n::A) {}
