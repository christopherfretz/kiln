// [dcl.fct.default]/5, [temp.inst]/5 (WP-3954): a non-constexpr specialization named in a default argument is
// queued when the argument is used. The member template's earlier use
// therefore puts its closure's call operator ahead of the others.
template<class T> int g(T t) { return t(); }

int efd(int x = g([] { return 1; })) { return x; }
static int sfd(int x = g([] { return 2; })) { return x; }
struct DA {
  static int member(int x = g([] { return 3; })) { return x; }
  static int out_of_line(int x = g([] { return 4; }));
  template<class T>
  static int templ(int x = g([] { return 5; }), int y = g([] { return 7; }));
};
int before() { return DA::templ<char>(0); }
inline int DA::out_of_line(int x) { return x; }
template<class T> int DA::templ(int x, int y) { return x + y; }
template<class T> int f(int x = g([] { return 6; })) { return x; }
template<> int f<short>(int x) { return x + 2; }

int after() {
  return efd() + sfd() + DA::member() + DA::out_of_line() +
         DA::templ<char>() + f<int>() + f<short>();
}
