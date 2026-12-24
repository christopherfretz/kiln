struct A { int a[2]; };
template<class... T> struct S { static constexpr A h{[] { return (int)sizeof(T); }()...}; };
int x = S<int>::h.a[0];
