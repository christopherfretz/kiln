namespace old {
inline int h() { return 1; }
}
namespace old {
int f() {
  struct L { int m() { return h(); } };
  auto l = [] { return L().m(); };
  return l();
}
}
int g() { return old::h(); }
