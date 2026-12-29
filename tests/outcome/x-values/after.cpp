struct P { const int* p; double d; int P::* m; void (*f)(); };
union U { int i; float f; };
struct H { U u; int a[2]; const char* s; };
int g[4]; int h;
void one(); void two();
int pointer() { static constexpr P v{&g[2], 1.5, nullptr, one}; return v.p != nullptr; }
int function() { static constexpr P v{nullptr, 1.5, nullptr, two}; return v.d > 0; }
int floating() { static constexpr P v{nullptr, 1.25, nullptr, one}; return v.d > 0; }
int active() { static constexpr H v{{.f = 0}, {1, 2}, "a"}; return v.a[0]; }
int text() { static constexpr H v{{.i = 0}, {1, 2}, "b"}; return v.a[0]; }
int past() { static constexpr const int* v = &g[4]; return v != nullptr; }
int same() { static constexpr H v{{.i = 0}, {1, 2}, "a"}; static constexpr P w{&h, 2.0, nullptr, two}; return v.a[0] + (w.p != nullptr); }
