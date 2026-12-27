// The lambda with an explicit object parameter stands in the pattern only:
// the instantiation discards it. g++ 13 knows no such parameter.
#if __GNUC__ != 13
#define SELF this auto self
#define CALL
#else
#define SELF auto self
#define CALL 1
#endif
int sink(int);
template <class T> struct H {
  int m;
  H() : m(({ if constexpr (sizeof(T) == 1) { auto n = [](SELF) { return 1; }; n(CALL); } 0; })
          + [] { static int s = sink(3); return ++s; }()) {}
};
int use() { H<int> h; return h.m; }
template <class T> int f() {
  if constexpr (sizeof(T) == 1) { auto n = [](SELF) { return 1; }; n(CALL); }
  return [] { static int s = sink(4); return ++s; }();
}
int used() { return f<int>(); }
