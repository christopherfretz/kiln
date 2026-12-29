namespace old {
inline int h() { return 1; }
}
namespace app {
int f() {
  struct L { int m() { return old::h(); } };
  auto l = [] { return L().m(); };
  return l();
}
}
int g() { return old::h(); }
