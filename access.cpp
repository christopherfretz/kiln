class O { struct Priv {}; public: struct A { template<class U> friend void f(U); }; };
template<class U> void f(U) {}
template<> void f(int) { O::Priv p; }
