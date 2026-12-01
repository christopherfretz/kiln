// Calls on class objects (spec/ast.md §18.13.10): overload resolution of
// `o(args)` searches the member `operator()` ([over.call.object]/1) and
// the conversion functions of the object's class to pointer or reference
// to function ([over.call.object]/2), whichever it selects (`+conversions`);
// a dependent call or subscript runs its member searches per
// instantiation.
//@ written-refs: operators-search-call.refs
using F = int (*)(int);
inline int inc(int x) { return x + 1; }
struct S {
  operator F() const { return inc; }
};
struct T {
  int operator()(int x) const { return x; }
};
int a = S{}(1);
int b = T{}(2);
template <class U> int c(U u) { return u(3); }
int d = c(S{}) + c(T{});
struct V {
  int v[2];
  int operator[](int i) const { return v[i]; }
};
template <class U> int at(U u) { return u[0]; }
int e = at(V{{1, 2}});
