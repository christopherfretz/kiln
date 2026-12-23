struct Base { char z(); };
template<class T> struct C : T { friend auto f(C* c) -> decltype(c->z()) { return 1; } };
int main() { C<Base> x; return f(&x) - 1; }
