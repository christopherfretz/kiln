template<class T> constexpr int a(T) {
  struct L { __attribute__((constructor)) static void m() {} };
  return 1;
}
template<class T> constexpr int b(T) {
  struct L { __attribute__((constructor)) static void m() {} };
  return 2;
}
static_assert(b(0) == 2);
static_assert(a(0) == 1);
