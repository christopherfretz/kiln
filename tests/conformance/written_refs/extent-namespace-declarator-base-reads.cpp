// Base-choice reads in a namespace-scope declaration (spec/ast.md
// §18.14.11). A member found through a class template specialization whose
// base choice missed (`SN<long>::mv`, `SN<long>::mt`; `SN<long>`'s base
// follows `W`'s `noexcept`) is a rule L read, queued until the holder
// closes. A namespace-scope declaration takes its decl-specifiers' reads for
// every declarator, and a declarator's own reads for that declarator alone,
// so the queued reads are applied at the end of the decl-specifiers, before
// an initializer, and at the end of each declarator. Each `k` row charges
// while its value flips; `cd2`, the clean second declarator, stays complete.
// `k3` (an alias-declaration) and `km` (a class's static member) are the
// controls that charged before.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-namespace-declarator-base-reads.refs
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {
  static constexpr int mv = 1;
  using mt = int;
};
struct Other {
  static constexpr int mv = 2;
  using mt = char;
};
template <class T> struct SN : Pick<noexcept(W<T>()), Meta, Other>::type {};
template <class T> using Ret = decltype(((T *)0)->f());

// A variable's initializer and its declared type.
constexpr int vbase = SN<long>::mv;
template <class T> using XV2 = IC<int, vbase + sizeof(T)>;
using kv2 = XV2<int>;
constexpr SN<long>::mt vt = 0;
template <class T> using XV1 = IC<int, sizeof(vt) + sizeof(T)>;
using kv1 = XV1<int>;
// A function declaration's return type and default argument, a typedef.
SN<long>::mt fdecl();
struct U1 { decltype(fdecl()) f() const; };
using k1 = Ret<U1>;
SN<long>::mt fd2(int = SN<long>::mv);
struct UF2 { decltype(fd2()) f() const; };
using kf2 = Ret<UF2>;
typedef SN<long>::mt A4;
struct U4 { A4 f() const; };
using k4 = Ret<U4>;
// A declarator's own read charges it alone: `d2` is clean.
constexpr int d1 = SN<long>::mv, d2 = 7;
template <class T> using XD1 = IC<int, d1 + sizeof(T)>;
using kd1 = XD1<int>;
template <class T> using XD2 = IC<int, d2 + sizeof(T)>;
using cd2 = XD2<int>;
// The decl-specifiers' read is every declarator's, and a non-constexpr
// variable's declared type is no initializer read.
constexpr SN<long>::mt e1 = 0, e2 = 0;
template <class T> using XE2 = IC<int, sizeof(e2) + sizeof(T)>;
using ke2 = XE2<int>;
SN<long>::mt nv = 0;
struct UN { decltype(nv) f() const; };
using kn = Ret<UN>;
// Controls: an alias-declaration and a class's static member.
using A3 = SN<long>::mt;
struct U3 { A3 f() const; };
using k3 = Ret<U3>;
struct HM { static constexpr int m = SN<long>::mv; };
template <class T> using XM = IC<int, HM::m + sizeof(T)>;
using km = XM<int>;
