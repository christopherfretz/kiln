// [dcl.init.general]/16.6.1, [class.temporary]/4: `C{C{x}}` is one object,
// which has a node of its own for its written extent (WP-6087). That node
// passes a destroyed temporary on: a list around it (`take({C{C{2}}})`) and
// an instantiation that makes it again (`C{(C{(int)sizeof(T)})}`) must not
// destroy it a second time. The same for the result of a conversion function
// in a list (`take({C{conv}})`).
//@ expect: run
//@ std: c++20
//@ stdout: argument: 2 1/1
//@ stdout: argument in parentheses: 3 1/1
//@ stdout: return: 4 1/1
//@ stdout: instantiated: 4 1/1
//@ stdout: instantiated, no parentheses: 4 1/1
//@ stdout: instantiated list: 4 1/1
//@ stdout: initializer list: 7 2/2
//@ stdout: converted: 8 1/1
//@ stdout: converted in a list: 8 1/1
//@ stdout: converted, in a list, in parentheses: 8 1/1
//@ stdout: static: 6 1/0
extern "C" int printf(const char *, ...);
namespace std {
template <class T> struct initializer_list {
  const T *b;
  decltype(sizeof 0) n;
};
}
int made, gone;
struct C {
  int n;
  C(int v) : n(v) { ++made; }
  C(const C &o) : n(o.n + 100) { ++made; }
  ~C() { ++gone; }
};
struct Conv {
  operator C() { return C(8); }
};
int take(C c) { return c.n; }
int sum(std::initializer_list<C> l) { return l.b[0].n + l.b[1].n; }
C ret() { return {C{C{4}}}; }
template <class T> C ret1() { return C{(C{(int)sizeof(T)})}; }
template <class T> C ret2() { return C{C{(int)sizeof(T)}}; }
template <class T> C ret3() { return {C{(C{(int)sizeof(T)})}}; }
#define FORM(name, ...) \
  { \
    made = gone = 0; \
    int r = __VA_ARGS__; \
    printf("%s: %d %d/%d\n", name, r, made, gone); \
  }
int kept() {
  static C s{C{C{6}}};
  return s.n;
}
int main() {
  Conv conv;
  FORM("argument", take({C{C{2}}}))
  FORM("argument in parentheses", take({C{(C{3})}}))
  FORM("return", ret().n)
  FORM("instantiated", ret1<int>().n)
  FORM("instantiated, no parentheses", ret2<int>().n)
  FORM("instantiated list", ret3<int>().n)
  FORM("initializer list", sum({C{C{3}}, C{(C{4})}}))
  FORM("converted", take(C{C{conv}}))
  FORM("converted in a list", take({C{conv}}))
  FORM("converted, in a list, in parentheses", take({C{(C{conv})}}))
  FORM("static", kept())
}
