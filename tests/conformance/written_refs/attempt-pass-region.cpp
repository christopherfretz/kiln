// A passed `Deduce` step contradicts a failed key when the regions of the
// function type it substituted contain the region of the key's failing
// point (WP-5001, spec/ast.md §18.14.12). A call substitutes the parameter
// types and a leading return type, a declaration the whole type but its
// exception specification, an address the whole type. Each `fN` fails while
// its `K` is incomplete and passes once it is complete.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-pass-region.refs
void takel(int (*)(long));
// Call fails in a parameter type, address passes: diverged.
namespace c2 { struct K; }
template <class T> int f2(typename T::type *) { return 0; }
template <class T> int f2(long) { return 0; }
int x2 = f2<c2::K>(0L);
namespace c2 { struct K { using type = int; }; }
int (*p2)(int *) = f2<c2::K>;
// Address fails in a parameter type, call passes: diverged.
namespace c3 { struct K; }
template <class T> int f3(typename T::type *) { return 0; }
template <class T> int f3(long) { return 0; }
void q3() { takel(f3<c3::K>); }
namespace c3 { struct K { using type = int; }; }
int x3 = f3<c3::K>(nullptr);
// Declaration fails in a parameter type, address passes: diverged.
namespace c6 { struct K; }
template <class T> int f6(typename T::type *) { return 0; }
template <class T> int f6(long) { return 0; }
template <> int f6<c6::K>(long) { return 1; }
namespace c6 { struct K { using type = int; }; }
int (*p6)(int *) = f6<c6::K>;
// Call fails in a parameter type, declaration passes: diverged.
namespace c7 { struct K; }
template <class T> int f7(typename T::type *) { return 0; }
template <class T> int f7(long) { return 0; }
int x7 = f7<c7::K>(0L);
namespace c7 { struct K { using type = int; }; }
template <> int f7<c7::K>(int *) { return 1; }
// Address fails in the trailing return type, only a call follows, which
// never substitutes it: not diverged.
namespace t1 { struct K; }
template <class T> auto ft(int) -> typename T::type;
template <class T> int ft(long) { return 0; }
void qt() { takel(ft<t1::K>); }
namespace t1 { struct K { using type = int; }; }
int xt = ft<t1::K>(0L);
// Call fails in a leading return type, a call passes: diverged.
namespace l1 { struct K; }
template <class T> typename T::type fl(int) { return 0; }
template <class T> int fl(long) { return 0; }
int xl1 = fl<l1::K>(0);
namespace l1 { struct K { using type = int; }; }
int xl2 = fl<l1::K>(0);
// Call fails in a leading return type, an address passes: diverged.
namespace l2 { struct K; }
template <class T> typename T::type fm(int) { return 0; }
template <class T> int fm(long) { return 0; }
int xm = fm<l2::K>(0);
namespace l2 { struct K { using type = int; }; }
int (*pm)(int) = fm<l2::K>;
// Address fails in the exception specification, an address passes:
// diverged.
namespace e1 { struct K; }
template <class T> int fe(int) noexcept(sizeof(typename T::type) > 0) { return 0; }
template <class T> int fe(long) { return 0; }
void qe() { takel(fe<e1::K>); }
namespace e1 { struct K { using type = int; }; }
int (*pe2)(int) = fe<e1::K>;
// Address fails in the exception specification, then only a declaration
// and a call pass, neither substituting it: not diverged.
namespace e2 { struct K; }
template <class T> int fg(int) noexcept(sizeof(typename T::type) > 0) { return 0; }
template <class T> int fg(long) { return 0; }
void qg() { takel(fg<e2::K>); }
namespace e2 { struct K { using type = int; }; }
template <> int fg<e2::K>(int) noexcept { return 1; }
int xg = fg<e2::K>(0);
