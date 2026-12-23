// [over.match.class.deduct]/1, [expr.prim.req.general]/5: an implicit
// deduction guide keeps the requires-clause of its constructor with the
// guide's own parameters in it, also when a requires-expression there names
// the constructor's parameter in a requirement before the last one.
//@ std: c++20
//@ expect: run
//@ strict-diags
struct Y { using x = int; char c[1]; };
struct Z { using x = int; char c[2]; };
struct N { char c[1]; };
template <bool B> struct If {};
template <> struct If<true> { using type = int; };

// 10 * (deduces from (Z, Y)) + (deduces from (Y, Z)), 1 for yes and 2 for no.
template <class A, class T, class U>
auto pick(int) -> decltype(A::make(T{}, U{}), 1) { return 1; }
template <class A, class T, class U> int pick(long) { return 2; }
template <class A> int both() { return pick<A, Z, Y>(0) * 10 + pick<A, Y, Z>(0); }

template <class T> struct Trailing {
  template <class U> Trailing(T, U)
    requires requires(U u) { requires sizeof(u) == 1; typename T::x; } {}
};
struct ATrailing { template <class T, class U> static auto make(T t, U u) -> decltype(Trailing(t, u)); };

template <class T> struct Head {
  template <class U>
    requires requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; }
  Head(T, U) {}
};
struct AHead { template <class T, class U> static auto make(T t, U u) -> decltype(Head(t, u)); };

// Below another operator, in a nested requirement, over a pack.
template <class T> struct Or {
  template <class U> Or(T, U)
    requires (T::nope || !!requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; }) {}
};
struct AOr { template <class T, class U> static auto make(T t, U u) -> decltype(Or(t, u)); };
template <class T> struct Nested {
  template <class U> Nested(T, U)
    requires requires(U u) {
      requires requires(T t) { typename If<sizeof(U) == 1>::type; typename T::x; };
      typename U::x;
    } {}
};
struct ANested { template <class T, class U> static auto make(T t, U u) -> decltype(Nested(t, u)); };
template <class T> struct Pack {
  template <class... U> Pack(T, U...)
    requires requires(U... u) { typename If<(sizeof(U) + ...) == 1>::type; typename T::x; } {}
};
struct APack { template <class T, class U> static auto make(T t, U u) -> decltype(Pack(t, u)); };

// In a default template argument and in a parameter's type.
template <class T> struct Default {
  template <class U, bool B = requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; }>
  Default(T, U, typename If<B>::type = 0) {}
};
struct ADefault { template <class T, class U> static auto make(T t, U u) -> decltype(Default(t, u)); };

// A member class template, whose guide also has the enclosing level.
struct W { using w = int; };
template <class O> struct M {
  template <class T> struct G {
    template <class U> G(T, U)
      requires requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; typename O::w; } {}
  };
};
struct AMember { template <class T, class U> static auto make(T t, U u) -> decltype(M<W>::G(t, u)); };
struct AMemberNo { template <class T, class U> static auto make(T t, U u) -> decltype(M<Y>::G(t, u)); };

// The control: no guide.
struct AWritten { template <class T, class U> static auto make(T t, U u) -> decltype(Trailing<T>(t, u)); };

// The requirement that fails is the first, the middle or the last one, and
// never an error of the class.
template <class T> struct Three {
  template <class U> Three(T, U)
    requires requires(U u) { typename U::x; requires sizeof(U) == 1; typename T::x; } {}
};
template <class T, class U> constexpr bool three = requires(T t, U u) { Three(t, u); };

int main() {
  if (both<ATrailing>() != 12) return 1;
  if (both<AHead>() != 12) return 2;
  if (both<AOr>() != 12) return 3;
  if (both<ANested>() != 12) return 4;
  if (both<APack>() != 12) return 5;
  if (both<ADefault>() != 12) return 6;
  if (both<AWritten>() != 12) return 7;
  if (both<AMember>() != 12) return 8;
  if (both<AMemberNo>() != 22) return 9;
  if (!three<Y, Y> || three<Y, N> || three<Y, Z> || three<N, Y> || three<N, N>) return 10;
}
