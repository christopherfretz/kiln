// [class.access.general]/7, [expr.new]/9, spec/ast.md §5.8 "Position"
// (WP-6073): the default constructor of the elements that a use leaves out
// is accessible where the initializer is written, in a friend. clang checks
// the access where the initializer is used and refuses this.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang refuses it
//@ stdout: 5 5
extern "C" int printf(const char *, ...);
constexpr int line(int l = __builtin_LINE()) { return l; }
template <class T> class Private {
  Private(T c = T(5)) : v(c) {}
  friend struct Friend;
public:
  int v;
  Private(int x, int) : v(x) {}
};
#define NEW new Private<char>[line() < 1000 ? 2 : 4]{{1, 1}, {2, 2}}
struct Friend {
  Private<char> *p = NEW;
  static int argument(Private<char> *p = NEW) { return p[3].v; }
};
#line 1000
int main() { printf("%d %d\n", Friend{}.p[3].v, Friend::argument()); }
