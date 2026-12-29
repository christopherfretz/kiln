template <class T> struct O { struct S { unsigned x = 0; T y = 5; }; };
template <auto V> int f() { return 1; }
int g() { return f<O<int>::S{}>(); }
