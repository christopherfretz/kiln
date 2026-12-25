// [class.access.general]/7, [expr.new]/9, spec/ast.md §5.8 "Position"
// (WP-6073): the default constructor of the elements that a use leaves out
// is accessible where the initializer is written, in a friend. clang checks
// the access where the initializer is used and refuses this. It also
// instantiates the default argument of a constructor that is not constexpr
// for the use in the template, which is never instantiated.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang refuses it
//@ stdout: 5 5 2
extern "C" int printf(const char *, ...);
constexpr int line(int l = __builtin_LINE()) { return l; }
template <class T> class Private {
  Private(T c = T(5)) : v(c) {}
  friend struct Friend;
public:
  int v;
  Private(int x, int) : v(x) {}
};
#define NEW(...) new __VA_ARGS__[line() < 1000 ? 2 : 4]{{1, 1}, {2, 2}}
struct Friend {
  Private<char> *p = NEW(Private<char>);
  static int argument(Private<char> *p = NEW(Private<char>)) { return p[3].v; }
};
template <class T> struct Call {
  int v;
  Call(int x, int) : v(x) {}
  Call(int c = T::nothing) : v(c) {}
};
struct CallUses { Call<int> *p = NEW(Call<int>); };
int two = CallUses{}.p[1].v;
#line 1000
template <class T> int never() { return CallUses{}.p[1].v; }
int main() { printf("%d %d %d\n", Friend{}.p[3].v, Friend::argument(), two); }
