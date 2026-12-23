namespace acme { struct Base { int m() { return 1; } }; }
struct Own { int m() { return 2; } };
struct D : acme::Base, Own { struct acme { using Base = Own; }; };
template<class T> int f(T) { struct L : T {} l; return l.acme::Base::m(); }
int main() { return f(D{}); }
