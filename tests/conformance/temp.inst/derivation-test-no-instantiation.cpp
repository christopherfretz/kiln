// [temp.inst]/2: a derivation test instantiates only the class tested as
// derived, and a conversion that needs no derivation test instantiates
// nothing: none of these conversions instantiates `E<long>` or `E<int>`,
// whose definition would be a hard error (WP-5056). As clang 19 and 22.
//@ expect: compile-ok
//@ std: c++17
//@ strict-diags
template <class T> struct E { typename T::nope x; };
struct M { int d; };

// The same class: no derivation test.
E<long> *pe();
E<long> *q1 = pe();
E<int> &re();
const E<int> &q2 = re();

// Base to derived pointer: only the source `M` would be the derived class.
M *pm();
char u(E<long> *);
int u(...);
static_assert(sizeof(u(pm())) == sizeof(int), "");

// A conversion function's reference result to a non-class type.
struct Src { operator E<long> &(); };
char v(int);
int v(...);
static_assert(sizeof(v(Src())) == sizeof(int), "");

// A reference to an unrelated class bound through a constructor:
// `M` is tested as derived from `E<long>`, `E<long>` is not completed.
struct W { W(const E<long> &); };
M &mr();
char y(W);
int y(...);
static_assert(sizeof(y(mr())) == sizeof(int), "");
