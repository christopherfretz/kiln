// The classes of trivially-copyable-table.cpp and
// ../ext.traits/has-trivial-copy-assign-table.cpp (WP-6272).
constexpr bool same(const char *want, const char *got) {
  for (; *want; ++want, ++got) {
    char w = *want;
#ifdef __clang__
    if (w == 'y') w = '1';
    if (w == 'n') w = '0';
#else
    if (w == 'y' || w == 'n') continue;
#endif
#if defined(__clang__) && !defined(__KILN__)
    if (w == 'c') w = '0';
    if (w == 'd') w = '1';
#else
    if (w == 'c') w = '1';
    if (w == 'd') w = '0';
#endif
    if (w != *got) return false;
  }
  return !*got;
}

// The member's class: every special member is defaulted but the ones its name
// says. n: user-provided, x: deleted, p: private and user-provided. only: only
// these are declared (n, x, or d: defaulted).
struct X_triv { int i; X_triv() = default; X_triv(const X_triv &) = default; X_triv(X_triv &&) =
    default; X_triv &operator=(const X_triv &) = default; X_triv &operator=(X_triv &&) =
    default; ~X_triv() = default; };
struct X_DC_n { int i; X_DC_n(); X_DC_n(const X_DC_n &) = default; X_DC_n(X_DC_n &&) = default;
    X_DC_n &operator=(const X_DC_n &) = default; X_DC_n &operator=(X_DC_n &&) = default;
    ~X_DC_n() = default; };
struct X_DC_x { int i; X_DC_x() = delete; X_DC_x(const X_DC_x &) = default; X_DC_x(X_DC_x &&) =
    default; X_DC_x &operator=(const X_DC_x &) = default; X_DC_x &operator=(X_DC_x &&) =
    default; ~X_DC_x() = default; };
struct X_DC_p { int i; X_DC_p(const X_DC_p &) = default; X_DC_p(X_DC_p &&) = default; X_DC_p
    &operator=(const X_DC_p &) = default; X_DC_p &operator=(X_DC_p &&) = default; ~X_DC_p() =
    default; private: X_DC_p(); };
struct X_CC_n { int i; X_CC_n() = default; X_CC_n(const X_CC_n &); X_CC_n(X_CC_n &&) = default;
    X_CC_n &operator=(const X_CC_n &) = default; X_CC_n &operator=(X_CC_n &&) = default;
    ~X_CC_n() = default; };
struct X_CC_x { int i; X_CC_x() = default; X_CC_x(const X_CC_x &) = delete; X_CC_x(X_CC_x &&) =
    default; X_CC_x &operator=(const X_CC_x &) = default; X_CC_x &operator=(X_CC_x &&) =
    default; ~X_CC_x() = default; };
struct X_CC_p { int i; X_CC_p() = default; X_CC_p(X_CC_p &&) = default; X_CC_p &operator=(const
    X_CC_p &) = default; X_CC_p &operator=(X_CC_p &&) = default; ~X_CC_p() = default; private:
    X_CC_p(const X_CC_p &); };
struct X_MC_n { int i; X_MC_n() = default; X_MC_n(const X_MC_n &) = default; X_MC_n(X_MC_n &&);
    X_MC_n &operator=(const X_MC_n &) = default; X_MC_n &operator=(X_MC_n &&) = default;
    ~X_MC_n() = default; };
struct X_MC_x { int i; X_MC_x() = default; X_MC_x(const X_MC_x &) = default; X_MC_x(X_MC_x &&) =
    delete; X_MC_x &operator=(const X_MC_x &) = default; X_MC_x &operator=(X_MC_x &&) = default;
    ~X_MC_x() = default; };
struct X_MC_p { int i; X_MC_p() = default; X_MC_p(const X_MC_p &) = default; X_MC_p
    &operator=(const X_MC_p &) = default; X_MC_p &operator=(X_MC_p &&) = default; ~X_MC_p() =
    default; private: X_MC_p(X_MC_p &&); };
struct X_CA_n { int i; X_CA_n() = default; X_CA_n(const X_CA_n &) = default; X_CA_n(X_CA_n &&) =
    default; X_CA_n &operator=(const X_CA_n &); X_CA_n &operator=(X_CA_n &&) = default;
    ~X_CA_n() = default; };
struct X_CA_x { int i; X_CA_x() = default; X_CA_x(const X_CA_x &) = default; X_CA_x(X_CA_x &&) =
    default; X_CA_x &operator=(const X_CA_x &) = delete; X_CA_x &operator=(X_CA_x &&) = default;
    ~X_CA_x() = default; };
struct X_CA_p { int i; X_CA_p() = default; X_CA_p(const X_CA_p &) = default; X_CA_p(X_CA_p &&) =
    default; X_CA_p &operator=(X_CA_p &&) = default; ~X_CA_p() = default; private: X_CA_p
    &operator=(const X_CA_p &); };
struct X_MA_n { int i; X_MA_n() = default; X_MA_n(const X_MA_n &) = default; X_MA_n(X_MA_n &&) =
    default; X_MA_n &operator=(const X_MA_n &) = default; X_MA_n &operator=(X_MA_n &&);
    ~X_MA_n() = default; };
struct X_MA_x { int i; X_MA_x() = default; X_MA_x(const X_MA_x &) = default; X_MA_x(X_MA_x &&) =
    default; X_MA_x &operator=(const X_MA_x &) = default; X_MA_x &operator=(X_MA_x &&) = delete;
    ~X_MA_x() = default; };
struct X_MA_p { int i; X_MA_p() = default; X_MA_p(const X_MA_p &) = default; X_MA_p(X_MA_p &&) =
    default; X_MA_p &operator=(const X_MA_p &) = default; ~X_MA_p() = default; private: X_MA_p
    &operator=(X_MA_p &&); };
struct X_DT_n { int i; X_DT_n() = default; X_DT_n(const X_DT_n &) = default; X_DT_n(X_DT_n &&) =
    default; X_DT_n &operator=(const X_DT_n &) = default; X_DT_n &operator=(X_DT_n &&) =
    default; ~X_DT_n(); };
struct X_DT_x { int i; X_DT_x() = default; X_DT_x(const X_DT_x &) = default; X_DT_x(X_DT_x &&) =
    default; X_DT_x &operator=(const X_DT_x &) = default; X_DT_x &operator=(X_DT_x &&) =
    default; ~X_DT_x() = delete; };
struct X_DT_p { int i; X_DT_p() = default; X_DT_p(const X_DT_p &) = default; X_DT_p(X_DT_p &&) =
    default; X_DT_p &operator=(const X_DT_p &) = default; X_DT_p &operator=(X_DT_p &&) =
    default; private: ~X_DT_p(); };
struct X_CC_MC_n { int i; X_CC_MC_n() = default; X_CC_MC_n(const X_CC_MC_n &);
    X_CC_MC_n(X_CC_MC_n &&); X_CC_MC_n &operator=(const X_CC_MC_n &) = default; X_CC_MC_n
    &operator=(X_CC_MC_n &&) = default; ~X_CC_MC_n() = default; };
struct X_CC_MC_x { int i; X_CC_MC_x() = default; X_CC_MC_x(const X_CC_MC_x &) = delete;
    X_CC_MC_x(X_CC_MC_x &&) = delete; X_CC_MC_x &operator=(const X_CC_MC_x &) = default;
    X_CC_MC_x &operator=(X_CC_MC_x &&) = default; ~X_CC_MC_x() = default; };
struct X_CA_MA_n { int i; X_CA_MA_n() = default; X_CA_MA_n(const X_CA_MA_n &) = default;
    X_CA_MA_n(X_CA_MA_n &&) = default; X_CA_MA_n &operator=(const X_CA_MA_n &); X_CA_MA_n
    &operator=(X_CA_MA_n &&); ~X_CA_MA_n() = default; };
struct X_CA_MA_x { int i; X_CA_MA_x() = default; X_CA_MA_x(const X_CA_MA_x &) = default;
    X_CA_MA_x(X_CA_MA_x &&) = default; X_CA_MA_x &operator=(const X_CA_MA_x &) = delete;
    X_CA_MA_x &operator=(X_CA_MA_x &&) = delete; ~X_CA_MA_x() = default; };
struct X_CC_CA_n { int i; X_CC_CA_n() = default; X_CC_CA_n(const X_CC_CA_n &);
    X_CC_CA_n(X_CC_CA_n &&) = default; X_CC_CA_n &operator=(const X_CC_CA_n &); X_CC_CA_n
    &operator=(X_CC_CA_n &&) = default; ~X_CC_CA_n() = default; };
struct X_CC_CA_x { int i; X_CC_CA_x() = default; X_CC_CA_x(const X_CC_CA_x &) = delete;
    X_CC_CA_x(X_CC_CA_x &&) = default; X_CC_CA_x &operator=(const X_CC_CA_x &) = delete;
    X_CC_CA_x &operator=(X_CC_CA_x &&) = default; ~X_CC_CA_x() = default; };
struct X_MC_MA_n { int i; X_MC_MA_n() = default; X_MC_MA_n(const X_MC_MA_n &) = default;
    X_MC_MA_n(X_MC_MA_n &&); X_MC_MA_n &operator=(const X_MC_MA_n &) = default; X_MC_MA_n
    &operator=(X_MC_MA_n &&); ~X_MC_MA_n() = default; };
struct X_MC_MA_x { int i; X_MC_MA_x() = default; X_MC_MA_x(const X_MC_MA_x &) = default;
    X_MC_MA_x(X_MC_MA_x &&) = delete; X_MC_MA_x &operator=(const X_MC_MA_x &) = default;
    X_MC_MA_x &operator=(X_MC_MA_x &&) = delete; ~X_MC_MA_x() = default; };
struct X_all4_n { int i; X_all4_n() = default; X_all4_n(const X_all4_n &); X_all4_n(X_all4_n
    &&); X_all4_n &operator=(const X_all4_n &); X_all4_n &operator=(X_all4_n &&); ~X_all4_n() =
    default; };
struct X_all4_x { int i; X_all4_x() = default; X_all4_x(const X_all4_x &) = delete;
    X_all4_x(X_all4_x &&) = delete; X_all4_x &operator=(const X_all4_x &) = delete; X_all4_x
    &operator=(X_all4_x &&) = delete; ~X_all4_x() = default; };
struct X_only_CC_n { int i; X_only_CC_n() = default; X_only_CC_n(const X_only_CC_n &); };
struct X_only_CA_n { int i; X_only_CA_n &operator=(const X_only_CA_n &); };
struct X_only_CC_d { int i; X_only_CC_d() = default; X_only_CC_d(const X_only_CC_d &) = default;
    };
struct X_moveonly_d { int i; X_moveonly_d() = default; X_moveonly_d(X_moveonly_d &&) = default;
    X_moveonly_d &operator=(X_moveonly_d &&) = default; };
struct X_moveonly_n { int i; X_moveonly_n() = default; X_moveonly_n(X_moveonly_n &&);
    X_moveonly_n &operator=(X_moveonly_n &&); };
struct X_only_MC_d { int i; X_only_MC_d() = default; X_only_MC_d(X_only_MC_d &&) = default; };
struct X_only_MC_n { int i; X_only_MC_n() = default; X_only_MC_n(X_only_MC_n &&); };
struct X_only_MA_n { int i; X_only_MA_n() = default; X_only_MA_n(const X_only_MA_n &) = default;
    X_only_MA_n &operator=(X_only_MA_n &&); };
struct X_pair { int i, j; X_pair() = default; X_pair(const X_pair &) = default; X_pair(X_pair
    &&) = default; X_pair &operator=(const X_pair &o) { i = o.i; return *this; } X_pair
    &operator=(X_pair &&o) noexcept { i = o.i; return *this; } };

// Around it.
template <class X> struct Member { X m; };
template <class X> struct Const { const X m; };
template <class X> struct Array { X m[2]; };
template <class X> struct ConstArray { const X m[2]; };
template <class X> struct Base : X {};
template <class X> struct VBase : virtual X {};
template <class X> union Union { X m; };
template <class X> struct AnonUnion { union { X m; int j; }; };
template <class X> struct Volatile { volatile X m; };
template <class X> struct ConstVolatile { const volatile X m; };
template <class X> struct Mutable { mutable X m; };
template <class X> struct Ref { X &m; };
template <class X> struct RefNext { int &r; X m; };
template <class X> struct ConstNext { const int c; X m; };
template <class X> struct Deep { Const<X> y; };
template <class X> struct DeepRef { RefNext<X> y; };
template <template <class> class A, class X> constexpr bool around(const char *want) {
const char got[] = {A<X>::v, A<Member<X>>::v, A<Const<X>>::v, A<Array<X>>::v,
                      A<ConstArray<X>>::v, A<Base<X>>::v, A<VBase<X>>::v, A<Union<X>>::v,
                      A<AnonUnion<X>>::v, A<Volatile<X>>::v, A<ConstVolatile<X>>::v,
                      A<Mutable<X>>::v, A<Ref<X>>::v, A<RefNext<X>>::v, A<ConstNext<X>>::v,
                      A<Deep<X>>::v, A<DeepRef<X>>::v, 0};
  return same(want, got);
}
//                         X itself, Member, Const, Array, ConstArray, Base, VBase, Union, AnonUnion,
//                         Volatile, ConstVolatile, Mutable, Ref, RefNext, ConstNext, Deep, DeepRef
