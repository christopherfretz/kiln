//@ expect: compile-ok
// [dcl.fct.default]/5, [temp.inst]/5 (WP-3984).
// Non-dependent calls in template patterns do not instantiate the
// definitions needed by a default argument until the call is instantiated.
template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
template<class T> struct Owner {
  int member(int x = f()) { return x; }
  int body() { return f(); }
};
template<class T> int local() {
  struct Local {
    int member(int x = f()) { return x; }
    int body() { return f(); }
  };
  return 0;
}
