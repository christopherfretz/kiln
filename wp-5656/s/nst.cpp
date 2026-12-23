namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); }; P &g(int); void use(const std::type_info &);
void f(int n) {
  [=](auto) { return [&](auto) { use(typeid(g(n))); }(0); }(0);
#ifdef B
  [&](auto) { return [&](auto) { use(typeid(g(n))); }(0); }(0);
  [&](auto) { return [&] { use(typeid(g(n))); }(); }(0);
  [&] { return [&](auto) { use(typeid(g(n))); }(0); }();
#endif
}
