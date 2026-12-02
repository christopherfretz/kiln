// [dcl.fct.default]/5, [temp.inst]/5, Itanium C++ ABI §5.1.8 (WP-3984).
// An eagerly instantiated constexpr function reserves its closure's
// internal mangling ID at the definition, before later global emissions.
template<class T> constexpr int g(T t) { return t(); }
constexpr int f(int x = g([] { return 1; })) { return x; }
constexpr int unused(int x = g([] { return 0; })) { return x; }
template<class T> int k(T t) { return t(); }
int a() { return k([] { return 2; }); }
int b() { return f(); }

struct DA {
  template<class T> static int templ(int x = k([] { return 3; }));
};
int before() { return DA::templ<char>(); }
template<class T> int DA::templ(int x) { return x; }
int after() { return DA::templ<int>(); }
int global = k([] { return 4; });
