// WP-4537: Class lookup starts at the type named by the specifier.
//@ written-refs: type-specifier-member-routes.refs
//@ std: c++26
//@ args: -freflection -fkiln-written-ref-keys
//@ skip(clang): clang does not implement P2996 reflection
struct Base {
  static constexpr int value = 3;
  using result = int;
  static constexpr int call(int) { return 1; }
};

template<class T> struct W : Base {
  using Base::call;
  static constexpr int call(long) { return 2; }
};

static_assert(decltype(W<int>{})::value == 3);
using FromDecltype = typename decltype(W<int>{})::result;
static_assert(decltype(W<int>{})::call(1) == 1);
static_assert(decltype(W<int>{})::call(1L) == 2);
static_assert([:^^W<int>:]::value == 3);
using FromSplice = typename [:^^W:]<int>::result;

template<class T> constexpr int from_decltype() {
  return decltype(T{})::value;
}
template<class... Ts> constexpr int from_pack() {
  return Ts...[0]::value;
}
static_assert(from_decltype<W<int>>() == 3);
static_assert(from_pack<W<int>, W<long>>() == 3);

// Ordinary class-name and enum qualification keep their existing spelling
// and route conventions.
static_assert(W<int>::value == 3);
enum class E { item };
static_assert(decltype(E{})::item == E::item);

template<class... Ts>
using PackMember = typename Ts...[0]::result;
PackMember<W<int>, W<long>> keyed = 0;

template<class...> struct List {};
template<class... Ts> using OrdinaryPack = List<typename Ts::result...>;
OrdinaryPack<W<int>> ordinary_pack;
