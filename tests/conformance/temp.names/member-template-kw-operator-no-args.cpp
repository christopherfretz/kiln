// [temp.names]/5: `p->template operator()(1)` and `p->template operator+(1)`
// with deduced template arguments (no explicit `<args>`). Pre-existing gap
// split into follow-up WP-5531.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-5531 deduced member operator template prefixed by `template` without `<args>`

struct OpS {
  template<class T> int operator()(T x) { return x; }
  template<class T> int operator+(T x) { return x; }
};
template<class T> int f(T* p) { return p->template operator()(1) + p->template operator+(1); }
int use(OpS* s) { return f(s); }
