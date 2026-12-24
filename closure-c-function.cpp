struct A { int a[2]; };
template<class... T> int f() { A h{[] { return (int)sizeof(T); }()...}; return h.a[0]; }
int x = f<int>();
