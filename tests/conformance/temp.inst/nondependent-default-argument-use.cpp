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

// These declarations only need the enclosing specialization's member
// declarations. Its defaults wait until a call uses them.
template<class T> struct Unused {
  int size(int x = sizeof(f()));
  template<class U> int member_template(U, int x = f());
};
Unused<int> unused;
template<class T> struct UnusedExceptionSpec {
  void member() noexcept(noexcept(f())) {}
};
UnusedExceptionSpec<int> unused_exception_spec;

// Non-dependent types formed in the pattern stay resolved, even when
// substitution uses the enclosing declaration.
template<class T> struct Resolved {
  using Alias = decltype(f());
  decltype(f()) member() { return 0; }
};
Resolved<int>::Alias alias;
Resolved<int> resolved;
template<class T> int array_bound(T) {
  int values[sizeof(f())];
  return sizeof(values);
}
int size = array_bound(0);
