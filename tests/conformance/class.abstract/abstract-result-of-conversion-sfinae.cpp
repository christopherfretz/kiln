// [class.abstract]/3, [temp.deduct.general]/8, [expr.prim.req.general]/5: a
// conversion function's call that would create an object of an abstract class
// is a substitution failure, also in an unevaluated operand, so it removes a
// candidate, a constraint is not satisfied, and a type trait answers false
// (WP-5869). Forms that create no such object stay valid.
//@ std: c++20
namespace std {
class type_info;
}
struct Z {
  Z();
  Z(const Z &);
  virtual void f() = 0;
};
struct D : Z {
  void f();
};
struct W {
  operator Z() noexcept;
};
struct ToRef {
  operator Z &() noexcept;
};
struct ToDerived {
  operator D() noexcept;
};
struct ToAny {
  template <class T> operator T() noexcept;
};
struct FromRef {
  FromRef(const Z &) noexcept;
};
struct Aggregate {
  const Z &r;
};
void ref(const Z &) noexcept;
void val(Z) noexcept;

template <class> struct Type {};

template <class S> concept Reference = requires(S s) { ref(s); };
template <class S> concept Assign = requires(S s, Z &z) { z = s; };
template <class S> concept CastToRef = requires(S s) { static_cast<const Z &>(s); };
template <class S> concept Conditional = requires(S s, Z &z, bool b) { b ? z : s; };
template <class S> concept New = requires(S s) { new FromRef(s); };
template <class S> concept Member = requires(S s) { Aggregate{s}; };
template <class S> concept Sizeof = requires(S s, Z &z) { sizeof(z = s); };
template <class S> concept Noexcept = requires(S s) { noexcept(ref(s)); };
template <class S> concept Decltype = requires { typename Type<decltype(ref(S()))>; };
template <class S> concept Typeid = requires(S s) { typeid(ref(s)); };
template <class S> concept Value = requires(S s) { val(s); };
template <class S> concept Cast = requires(S s) { static_cast<Z>(s); };
template <class S> concept CStyleCast = requires(S s) { (Z)s; };
template <class S> concept Functional = requires(S s) { Z(s); };

// The conversion's result would be the abstract object.
static_assert(!Reference<W>);
static_assert(!Assign<W>);
static_assert(!CastToRef<W>);
static_assert(!Conditional<W>);
static_assert(!New<W>);
static_assert(!Member<W>);
static_assert(!Sizeof<W>);
static_assert(!Noexcept<W>);
static_assert(!Decltype<W>);
static_assert(!Typeid<W>);
static_assert(!Value<W>);
static_assert(!Cast<W>);
static_assert(!CStyleCast<W>);
static_assert(!Functional<W>);
static_assert(!Reference<ToAny>);

// An lvalue result, or a prvalue of a concrete derived class: nothing
// abstract is created for a reference.
static_assert(Reference<ToRef> && Reference<ToDerived>);
static_assert(Assign<ToRef> && Assign<ToDerived>);
static_assert(CastToRef<ToRef> && CastToRef<ToDerived>);
static_assert(New<ToRef> && New<ToDerived>);
static_assert(Member<ToRef> && Member<ToDerived>);
static_assert(Sizeof<ToRef> && Sizeof<ToDerived>);
static_assert(Noexcept<ToRef> && Noexcept<ToDerived>);
static_assert(Decltype<ToRef> && Decltype<ToDerived>);
static_assert(Typeid<ToRef> && Typeid<ToDerived>);

// Type traits.
static_assert(!__is_assignable(Z &, W));
static_assert(!__is_nothrow_assignable(Z &, W));
static_assert(!__is_constructible(const Z &, W));
static_assert(!__is_nothrow_constructible(const Z &, W));
static_assert(!__is_constructible(FromRef, W));
static_assert(__is_assignable(Z &, ToRef) && __is_assignable(Z &, ToDerived));
static_assert(__is_nothrow_constructible(const Z &, ToRef));
static_assert(__is_nothrow_constructible(const Z &, ToDerived));

// The candidate that converts to the abstract class drops out.
template <class S> constexpr auto pick(int) -> decltype(ref(S()), 0) { return 1; }
template <class S> constexpr int pick(long) { return 2; }
static_assert(pick<W>(0) == 2);
static_assert(pick<ToRef>(0) == 1);
static_assert(pick<ToDerived>(0) == 1);
