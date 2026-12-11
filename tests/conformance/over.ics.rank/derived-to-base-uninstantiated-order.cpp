// [over.best.ics]/6, [over.ics.rank]/4, [temp.inst]/2: an argument of a
// class derived from the parameter's class converts by a derived-to-base
// Conversion. Whether the class is derived depends on its completeness, so
// a class template specialization is instantiated to decide, at the
// argument: `f(Meta)` is a standard conversion and beats the user-defined
// conversion to `Other` whether `D<long>` was instantiated before (`D<int>`)
// or not (WP-5056; it used to be ambiguous on first use). As clang 19 and 22.
//@ expect: compile-ok
//@ std: c++17
//@ strict-diags
struct Meta { int d; };
template <class T> struct D : Meta {};
struct Other { Other(const Meta &); };
char f(Meta);
int f(Other);

// First use: the ranking instantiates `D<long>`.
D<long> &get();
static_assert(sizeof(::f(::get())) == 1, "");

// Instantiated before.
typedef char force[sizeof(D<int>)];
D<int> &get2();
static_assert(sizeof(::f(::get2())) == 1, "");

// Unqualified calls and other argument forms.
extern D<short> x;
D<char> mk();
void g() {
  static_assert(sizeof(f(x)) == 1, "");
  static_assert(sizeof(f(mk())) == 1, "");
}
