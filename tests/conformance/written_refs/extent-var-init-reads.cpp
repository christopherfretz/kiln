// A variable's initialization records the classes it reads (WP-5058,
// spec/ast.md §18.14.11), as a builtin trait's evaluation does: overload
// resolution and conversions read class definitions the built expression
// does not name (`X(Meta *)` is chosen over `X(Other *)` by a base query of
// `D6`). The initializer of a variable that is not local to a function
// runs under a read scope where it is written and where it is
// instantiated; when the subobject walk of a class it read misses, the
// variable enters `extent_miss`, and every read of its value charges (for
// a specialization, its pattern's bit stands for the non-dependent parts
// resolved once at the pattern). So the two variable template shapes
// (a conversion function's pointer result, a cast), a static data member
// of a class template (written and instantiated), a partial
// specialization, an `int` variable template, a trait in the initializer
// (one that reads bases or layout, `__is_pointer_interconvertible_base_of`
// and `__is_layout_compatible`, in a variable template and in a
// namespace-scope variable, included), a namespace-scope variable and a
// static data member of a non-template class charge, and so does any
// variable whose initializer reads one of those (a chain of variables of
// any kind: extent-var-init-chains.cpp). Every trait but a structural or qualifier
// one notes its operands, as `sizeof` does, so a base picked by a charged
// `BaseClause` key (`LB`) charges too. The same shapes over a clean class,
// a sibling variable, a pointer's size and a structural trait that reads
// no class definition (`__is_class(D6)`) stay complete. The other template
// definition parts record their reads the same way (WP-5078): the
// non-dependent parts of a function template's body, a default argument, a
// default member initializer and an enumerator charge, their clean twins
// stay complete (extent-part-reads.cpp has the other shapes). A non-template
// constexpr function body called by a variable template's initializer charges
// for a constructor's run (WP-5115: `G16`/`CG16`) and outside one (WP-5323:
// `G15`/`CG15`), with clean twins staying complete.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-reads.refs

template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC { static constexpr T value = V; };
struct Meta {};
struct Other {};
// `TrB<long>` reads an unkeyed `noexcept` (`extent_miss`), `TrBC` is clean.
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
struct D6 : TrB<long>::type {};
struct D6C : TrBC<long>::type {};
struct S { constexpr operator D6 *() const { return nullptr; } };
struct SC { constexpr operator D6C *() const { return nullptr; } };
struct X {
  int v;
  constexpr X(Meta *) : v(1) {}
  constexpr X(Other *) : v(2) {}
};
struct Hold { using Tgt = X; };
// A field type picked like `TrB` (`F6`, missed) and like `TrBC` (`F6C`).
template <class T> struct TrF { using type = typename Pick<noexcept(W<T>()), int, long>::type; };
template <class T> struct TrFC { using type = typename Pick<__is_same(T, long), int, long>::type; };
struct F6 { TrF<long>::type a; };
struct F6C { TrFC<long>::type a; };
struct FI { int a; };
// A base picked in a base clause (`HB<long>`'s `BaseClause` key charges)
// and by a pure base clause (`HBC`).
struct OB { int b; };
template <class T> struct HB : Pick<noexcept(W<T>()), Meta, OB>::type {};
template <class T> struct HBC : Pick<__is_same(T, long), Meta, OB>::type {};
struct LB : HB<long> {};
struct LBC : HBC<long> {};
struct FE {};

// 1. Charged (`unaccounted=1`).
template <class T> constexpr T v1 = X(S{}).v;
template <class T> using A1 = IC<T, v1<T>>;
using a1 = A1<int>;
template <class T> constexpr typename T::Tgt v2{(D6 *)nullptr};
template <class T> using A2 = IC<int, v2<T>.v>;
using a2 = A2<Hold>;
template <class T> struct C3 { static constexpr int k = X(S{}).v; };
template <class T> using A3 = IC<int, C3<T>::k>;
using a3 = A3<int>;
template <class T> struct C4 { static constexpr typename T::Tgt k{(D6 *)nullptr}; };
template <class T> using A4 = IC<int, C4<T>::k.v>;
using a4 = A4<Hold>;
template <class T> constexpr int v5 = 0;
template <class T> constexpr int v5<T *> = X(S{}).v;
template <class T> using A5 = IC<int, v5<T *>>;
using a5 = A5<int>;
template <class T> constexpr int v6 = X(S{}).v;
template <class T> using A6 = IC<int, v6<T>>;
using a6 = A6<int>;
template <class T> constexpr bool v7 = __is_convertible(D6 *, Meta *);
template <class T> using A7 = IC<bool, v7<T>>;
using a7 = A7<int>;
constexpr int n8 = X(S{}).v;
template <class T> using A8 = IC<int, n8 + 0 * sizeof(T)>;
using a8 = A8<int>;
struct Q9 { static constexpr int k = X(S{}).v; };
template <class T> using A9 = IC<int, Q9::k + 0 * sizeof(T)>;
using a9 = A9<int>;
template <class T> constexpr T v10 = n8;
template <class T> using A10 = IC<T, v10<T>>;
using a10 = A10<int>;
template <class T> constexpr T v11 = __is_pointer_interconvertible_base_of(Meta, D6) ? 1 : 2;
template <class T> using A11 = IC<T, v11<T>>;
using a11 = A11<int>;
constexpr int n12 = __is_pointer_interconvertible_base_of(Meta, D6) ? 1 : 2;
template <class T> using A12 = IC<int, n12 + 0 * sizeof(T)>;
using a12 = A12<int>;
template <class T> constexpr bool v13 = __is_layout_compatible(F6, FI);
template <class T> using A13 = IC<bool, v13<T>>;
using a13 = A13<int>;
template <class T> constexpr T v18 = __is_layout_compatible(LB, FE) ? 1 : 2;
template <class T> using A18 = IC<T, v18<T>>;
using a18 = A18<int>;
constexpr int n19 = __is_layout_compatible(LB, FE) ? 1 : 2;
template <class T> using A19 = IC<int, n19 + 0 * sizeof(T)>;
using a19 = A19<int>;
template <class T> constexpr T v20 = sizeof(LB) == 1 ? 1 : 2;
template <class T> using A20 = IC<T, v20<T>>;
using a20 = A20<int>;

// 2. Complete (`unaccounted=0`): the same shapes over the clean `D6C`, a
//    sibling variable that reads no missed class, and a pointer's size (a
//    pointee is not read).
template <class T> constexpr T cv1 = X(SC{}).v;
template <class T> using CA1 = IC<T, cv1<T>>;
using ca1 = CA1<int>;
template <class T> constexpr typename T::Tgt cv2{(D6C *)nullptr};
template <class T> using CA2 = IC<int, cv2<T>.v>;
using ca2 = CA2<Hold>;
template <class T> struct CC3 { static constexpr int k = X(SC{}).v; };
template <class T> using CA3 = IC<int, CC3<T>::k>;
using ca3 = CA3<int>;
constexpr int cn8 = X(SC{}).v;
template <class T> using CA8 = IC<int, cn8 + 0 * sizeof(T)>;
using ca8 = CA8<int>;
struct CQ9 { static constexpr int k = X(SC{}).v; };
template <class T> using CA9 = IC<int, CQ9::k + 0 * sizeof(T)>;
using ca9 = CA9<int>;
template <class T> constexpr T cs = X((Meta *)nullptr).v;
template <class T> using CS = IC<T, cs<T>>;
using cs1 = CS<int>;
template <class T> constexpr int cp = sizeof(D6 *);
template <class T> using CP = IC<int, cp<T>>;
using cp1 = CP<int>;
template <class T> constexpr bool ck = __is_class(T);
template <class T> using CK = IC<bool, ck<T>>;
using ck1 = CK<D6>;
template <class T> constexpr T cv11 = __is_pointer_interconvertible_base_of(Meta, D6C) ? 1 : 2;
template <class T> using CA11 = IC<T, cv11<T>>;
using ca11 = CA11<int>;
constexpr int cn12 = __is_pointer_interconvertible_base_of(Meta, D6C) ? 1 : 2;
template <class T> using CA12 = IC<int, cn12 + 0 * sizeof(T)>;
using ca12 = CA12<int>;
template <class T> constexpr bool cv13 = __is_layout_compatible(F6C, FI);
template <class T> using CA13 = IC<bool, cv13<T>>;
using ca13 = CA13<int>;
template <class T> constexpr T cv18 = __is_layout_compatible(LBC, FE) ? 1 : 2;
template <class T> using CA18 = IC<T, cv18<T>>;
using ca18 = CA18<int>;
constexpr int cn19 = __is_layout_compatible(LBC, FE) ? 1 : 2;
template <class T> using CA19 = IC<int, cn19 + 0 * sizeof(T)>;
using ca19 = CA19<int>;
template <class T> constexpr T cv20 = sizeof(LBC) == 1 ? 1 : 2;
template <class T> using CA20 = IC<T, cv20<T>>;
using ca20 = CA20<int>;

// 3. Former gaps, held by the member and namespace-scope declaration
// extents (WP-5068, WP-5062), the part read scopes (WP-5078), and the
// initializer function-run walk (WP-5115, WP-5323): a function template's
// body, default argument and default member initializer, a member enumerator
// (`g11`-`g14`), and a non-template function's body called by a variable
// template's initializer (`g15`, `g16`) or read by a key directly (`g17`).
template <class T> constexpr int f11() { return X(S{}).v; }
template <class T> using G11 = IC<int, f11<T>()>;
using g11 = G11<int>;
template <class T> constexpr int f12(T, int x = X(S{}).v) { return x; }
template <class T> using G12 = IC<int, f12(T{})>;
using g12 = G12<int>;
template <class T> struct Q13 { int m = X(S{}).v; };
template <class T> using G13 = IC<int, Q13<T>{}.m>;
using g13 = G13<int>;
template <class T> struct E14 { enum { v = X(S{}).v }; };
template <class T> using G14 = IC<int, E14<T>::v>;
using g14 = G14<int>;
template <class T> constexpr int cf11() { return X(SC{}).v; }
template <class T> using CG11 = IC<int, cf11<T>()>;
using cg11 = CG11<int>;
template <class T> constexpr int cf12(T, int x = X(SC{}).v) { return x; }
template <class T> using CG12 = IC<int, cf12(T{})>;
using cg12 = CG12<int>;
template <class T> struct CQ13 { int m = X(SC{}).v; };
template <class T> using CG13 = IC<int, CQ13<T>{}.m>;
using cg13 = CG13<int>;
template <class T> struct CE14 { enum { v = X(SC{}).v }; };
template <class T> using CG14 = IC<int, CE14<T>::v>;
using cg14 = CG14<int>;

// 4. Non-template constexpr function bodies called by a variable template's
//    initializer (`G15`, WP-5323; `G16`, WP-5115) charge as `G17` does.
constexpr int fx() { return X(S{}).v; }
template <class T> constexpr T v15 = fx();
template <class T> using G15 = IC<T, v15<T>>;
using g15 = G15<int>;
struct X2 {
  int v;
  constexpr X2(int) : v(X(S{}).v) {}
};
template <class T> constexpr T v16 = X2(0).v;
template <class T> using G16 = IC<T, v16<T>>;
using g16 = G16<int>;
template <class T> using G17 = IC<int, fx() + 0 * sizeof(T)>;
using g17 = G17<int>;

// The clean twins of `G16` (WP-5115) and `G15` (WP-5323).
struct CX2 {
  int v;
  constexpr CX2(int) : v(X(SC{}).v) {}
};
template <class T> constexpr T cv16 = CX2(0).v;
template <class T> using CG16 = IC<T, cv16<T>>;
using cg16 = CG16<int>;
constexpr int cfx() { return X(SC{}).v; }
template <class T> constexpr T cv15 = cfx();
template <class T> using CG15 = IC<T, cv15<T>>;
using cg15 = CG15<int>;
