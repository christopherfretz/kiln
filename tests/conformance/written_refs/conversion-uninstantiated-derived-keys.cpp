// [over.match.copy]/1.2, [temp.inst]/2, spec/ast.md §18.14 (WP-5056): a
// conversion function yielding a class template specialization derived
// from the target instantiates it when a keyed substitution forms the
// conversion: the base-clause key of `ConvBase<Src>` (through
// `__is_convertible`, which keeps its fail-closed trait miss) and the
// deduction of `pick<Src3>` (a SFINAE copy-initialization, its base-clause
// key `PickBase<Src3>`). `D<long>` and `D<short>` are first instantiated
// there, `D<int>` and `D<char>` beforehand: their keys are the same, and
// the instantiation's base rows (`spec=D<...>`) are recorded either way.
// `Other` converts to nothing: false, and a failed deduction key.
//@ expect: compile-ok
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: conversion-uninstantiated-derived-keys.refs
struct Meta { int d; };
template <class T> struct Pick { using type = Meta; };
template <class T> struct D : Pick<T>::type {};
template <bool V> struct BoolBase { static constexpr bool value = V; };

struct Src { operator D<long>() const; };
struct Src2 { operator D<int>() const; };
struct Src3 { operator D<short>() const; };
struct Src4 { operator D<char>() const; };
struct Other {};
using force = decltype(sizeof(D<int>) + sizeof(D<char>));

template <class T> struct ConvBase : BoolBase<__is_convertible(T, Meta)> {};
template <class T, bool = ConvBase<T>::value> struct HoldConv {
  static constexpr bool ok = ConvBase<T>::value;
};

void take(Meta);
template <class T> auto pick(int) -> decltype(take(T()), BoolBase<true>{});
template <class T> BoolBase<false> pick(...);
template <class T> struct PickBase : decltype(pick<T>(0)) {};
template <class T, bool = PickBase<T>::value> struct HoldPick {};

static_assert(HoldConv<Src>::ok, "");
static_assert(HoldConv<Src2>::ok, "");
static_assert(!HoldConv<Other>::ok, "");
static_assert(PickBase<Src3>::value, "");
static_assert(PickBase<Src4>::value, "");
static_assert(!PickBase<Other>::value, "");
HoldPick<Src3> hp3;
HoldPick<Src4> hp4;
