export module init_capture_extended;
extern "C" int printf(const char *, ...);
struct Y {
  int v;
  constexpr Y(int v) : v(v) {}
  ~Y() { printf("~%d\n", v); }
};
export inline Y mk(int i) { return Y(i); }
export inline auto dyn = [&z = static_cast<const Y &>(mk(1))] { return z.v; };
export inline constexpr auto con = [&z = static_cast<const int &>(3)] { return z; };
export inline const auto &ref = [&z = static_cast<const Y &>(mk(4))] { return z.v; };
export inline int local() {
  int n;
  {
    auto l = [&z = static_cast<const Y &>(mk(5))] { return z.v; };
    printf("l ");
    n = l();
  }
  return n;
}
export template <class T> int inst(T i) {
  auto l = [&z = static_cast<const Y &>(mk(i))] { return z.v; };
  printf("t ");
  return l();
}
