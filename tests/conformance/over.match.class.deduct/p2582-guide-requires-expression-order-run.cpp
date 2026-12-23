// [over.match.class.deduct]/1.5 (P2582), [expr.prim.req.general]/5: a guide
// inherited from a base class keeps the base constructor's requires-clause,
// whose requires-expression names the constructor's parameter before the
// class's.
//@ std: c++23
//@ expect: run
//@ skip(clang): neither clang 19 nor clang 22 implements P2582; g++ 16.1 gives the same values
struct Y { using x = int; char c[1]; };
struct Z { using x = int; char c[2]; };
template <bool B> struct If {};
template <> struct If<true> { using type = int; };

template <class T> struct Base {
  template <class U> Base(T, U)
    requires requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; } {}
};
template <class T> struct Derived : Base<T> { using Base<T>::Base; };
template <class T, class U> auto trailing(int) -> decltype(Derived(T{}, U{}), 1) { return 1; }
template <class T, class U> int trailing(long) { return 2; }

template <class T> struct HeadBase {
  template <class U>
    requires requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; }
  HeadBase(T, U) {}
};
template <class T> struct HeadDerived : HeadBase<T> { using HeadBase<T>::HeadBase; };
template <class T, class U> auto head(int) -> decltype(HeadDerived(T{}, U{}), 1) { return 1; }
template <class T, class U> int head(long) { return 2; }

int main() {
  if (trailing<Z, Y>(0) * 10 + trailing<Y, Z>(0) != 12) return 1;
  if (head<Z, Y>(0) * 10 + head<Y, Z>(0) != 12) return 2;
}
