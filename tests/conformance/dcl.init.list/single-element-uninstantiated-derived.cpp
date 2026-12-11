// [dcl.init.list]/3.2, [temp.inst]/2: an aggregate initialized from a list
// holding one element of a derived class is initialized from that element.
// Whether the element's class is derived depends on its completeness, so a
// class template specialization not instantiated yet is instantiated then,
// and the answer does not depend on an earlier instantiation: `D<long>`,
// `D<short>` and `D<char>` are first instantiated by the initialization,
// `D<int>` beforehand (WP-5056). Matches clang 19 and 22.
//@ expect: compile-ok
//@ std: c++17
//@ strict-diags
struct Meta { int d; };
template <class T> struct D : Meta {};

// Not instantiated before the initialization.
extern D<long> x;
void f() {
  Meta a{x};
  Meta b = {x};
  Meta *p = new Meta{x};
  (void)Meta{x};
  (void)a; (void)b; (void)p;
}

// Instantiated before: the same answers.
using force = decltype(sizeof(D<int>));
extern D<int> y;
void g() { Meta a{y}; Meta b = {y}; (void)a; (void)b; }

// A reference and a call.
extern D<short> &r;
D<char> mk();
void h() { Meta a{r}; Meta b = {mk()}; (void)a; (void)b; }
