template<class T> struct A { int f() requires requires { [] { return T{}; }; } { return 1; } };
template<class T> requires requires { [] { return T{}; }; } int z(T) { return 2; }
int use() { return A<int>{}.f() + z(0); }
