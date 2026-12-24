// [class.prop]/1, [class.copy.assign]/7,9: the triviality, deletion, parameter
// type and exception specification of a class's implicit assignment operators
// do not depend on a friend declaration of its member template `operator=`,
// and a user-declared operator stays the only one (WP-6009).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
#define T(...) template<class U> constexpr __VA_ARGS__& operator=(const U&) { return *this; } int k
#define F(M) struct Z_##M { template<class U> friend constexpr M& M::operator=(const U&); }
// Trivially copyable, trivial copy assignment, trivial move assignment, copy
// assignable, nothrow copy assignable.
#define IS(M, a, b, c, d, e)                                                                       \
  static_assert(__is_trivially_copyable(M) == a && __is_trivially_assignable(M&, const M&) == b && \
                __is_trivially_assignable(M&, M&&) == c && __is_assignable(M&, const M&) == d &&   \
                __is_nothrow_assignable(M&, const M&) == e)
struct Plain { T(Plain); }; F(Plain); IS(Plain, 1, 1, 1, 1, 1);
constexpr int copied() { Plain a{1}; const Plain b{2}; a = b; return a.k; }
static_assert(copied() == 2);
template<class C> struct ZT { template<class U> friend constexpr C& C::operator=(const U&); };
struct ByTemplate { T(ByTemplate); }; ZT<ByTemplate> zt; IS(ByTemplate, 1, 1, 1, 1, 1);
struct InBody { T(InBody); template<class U> friend constexpr InBody& InBody::operator=(const U&); }; IS(InBody, 1, 1, 1, 1, 1);
struct Nested { T(Nested); struct Z { template<class U> friend constexpr Nested& Nested::operator=(const U&); }; }; IS(Nested, 1, 1, 1, 1, 1);

// Implicitly deleted.
int g;
struct Ref { T(Ref); int& r = g; }; F(Ref); IS(Ref, 1, 0, 0, 0, 0);
struct Const { T(Const); const int c = 0; }; F(Const); IS(Const, 1, 0, 0, 0, 0);

struct NonConstAssign { NonConstAssign& operator=(NonConstAssign&); };
struct NonConst { T(NonConst); NonConstAssign x; }; F(NonConst); IS(NonConst, 0, 0, 0, 1, 0);
struct ThrowAssign { ThrowAssign& operator=(const ThrowAssign&) noexcept(false); };
struct Throw { T(Throw); ThrowAssign x; }; F(Throw); IS(Throw, 0, 0, 0, 1, 0);
struct Virt : virtual Plain { template<class U> Virt& operator=(const U&) { return *this; } };
struct ZVirt { template<class U> friend Virt& Virt::operator=(const U&); }; IS(Virt, 0, 0, 0, 1, 1);

// User-declared.
struct Deleted { T(Deleted); Deleted& operator=(const Deleted&) = delete; }; F(Deleted); IS(Deleted, 1, 0, 0, 0, 0);
struct Defaulted { T(Defaulted); Defaulted& operator=(const Defaulted&) = default; }; F(Defaulted); IS(Defaulted, 1, 1, 1, 1, 1);
class Private { Private& operator=(const Private&) = default; public: T(Private); }; F(Private); IS(Private, 1, 0, 0, 0, 0);
struct OutOfClass { T(OutOfClass); OutOfClass& operator=(const OutOfClass&); }; F(OutOfClass);
OutOfClass& OutOfClass::operator=(const OutOfClass&) = default; IS(OutOfClass, 0, 0, 0, 1, 0);
struct MoveOnly { T(MoveOnly); MoveOnly& operator=(MoveOnly&&) = default; }; F(MoveOnly); IS(MoveOnly, 1, 0, 1, 0, 0);
