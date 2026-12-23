namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); }; P &g(int); void h(P &);
void a(int n) { (void)typeid(g(n)); }
void b(int n) { h(g(n)); }
void c(int n) { [&] { (void)typeid(g(n)); }(); }
void d(int n) { [&] { h(g(n)); }(); }
void e(int n) { n = 1; (void)typeid(g(n)); }
