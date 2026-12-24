// [class.compare.default]/4: the implicit `operator==` of a defaulted
// `operator<=>` has the same parameters and trailing requires-clause; a
// clause that names a parameter is checked for the `==` as for the `<=>`
// (WP-5795). `all<W>` is 7 when `==`, `!=` and `<` of two `W` are valid.
//@ expect: compile-ok
#include "../cmp.categories/Inputs/compare.h"
struct Y { static constexpr bool v = true; int m; };
struct Z { int m; };
struct N { static constexpr bool v = false; };
template<class W> constexpr int all =
    requires(const W& a, const W& b) { a == b; } * 1 +
    requires(const W& a, const W& b) { a != b; } * 2 +
    requires(const W& a, const W& b) { a < b; } * 4;

// A member: the clause names the parameter, `this`, both, or neither.
template<class T> struct Param { int n; T t() const; auto operator<=>(const Param& w) const requires requires { w.t().m; } = default; };
template<class T> struct This { int n; T t() const; auto operator<=>(const This& w) const requires requires { this->t().m; } = default; };
template<class T> struct Both { int n; T t() const; auto operator<=>(const Both& w) const requires requires { this->t().m; w.t().m; } && (T::v) = default; };
template<class T> struct Size { int n; auto operator<=>(const Size& w) const requires (T::v && sizeof(w) == sizeof(int)) = default; };
template<class T> struct Type { int n; T t() const; auto operator<=>(const Type& w) const requires (decltype(w.t())::v) = default; };
template<class T> struct Members { int n; static constexpr bool ok = T::v; auto operator<=>(const Members&) const requires (ok) = default; };
static_assert(all<Param<Y>> == 7 && all<Param<N>> == 0);
static_assert(all<This<Y>> == 7 && all<This<N>> == 0);
static_assert(all<Both<Y>> == 7 && all<Both<N>> == 0);
static_assert(all<Size<Y>> == 7 && all<Size<N>> == 0);
static_assert(all<Type<Y>> == 7 && all<Type<N>> == 0);
static_assert(all<Members<Y>> == 7 && all<Members<N>> == 0);

// A friend has two parameters, a member with an explicit object parameter
// too.
template<class T> struct Friend { int n; T t() const; friend auto operator<=>(const Friend& a, const Friend& b) requires requires { a.t().m; b.t().m; } = default; };
template<class T> struct Second { int n; T t() const; friend auto operator<=>(const Second&, const Second& b) requires requires { b.t().m; } = default; };
template<class T> struct Value { int n; T t() const; friend auto operator<=>(Value a, Value b) requires requires { a.t().m; b.t().m; } = default; };
template<class T> struct Object { int n; T t() const; auto operator<=>(this const Object& a, const Object& b) requires requires { a.t().m; b.t().m; } = default; };
static_assert(all<Friend<Y>> == 7 && all<Friend<N>> == 0);
static_assert(all<Second<Y>> == 7 && all<Second<N>> == 0);
static_assert(all<Value<Y>> == 7 && all<Value<N>> == 0);
static_assert(all<Object<Y>> == 7 && all<Object<N>> == 0);

// A friend declared again after the instantiation of its class: the last
// declaration names its parameters differently.
template<class T> struct RF { int n; T t() const; friend std::strong_ordering operator<=>(const RF& a, const RF& b) requires requires { a.t().m; b.t().m; } = default; };
template struct RF<Y>;
std::strong_ordering operator<=>(const RF<Y>& p, const RF<Y>& q);
static_assert(all<RF<Y>> == 7 && all<RF<N>> == 0);

// Classes in a class template: their clauses name what each level gives.
template<class T> struct Outer {
  struct In { int n; T t() const; auto operator<=>(const In& w) const requires requires { w.t().m; } = default; };
  template<class U> struct Tmpl { int n; T t() const; U u() const; auto operator<=>(const Tmpl& w) const requires requires { w.t().m; w.u().m; } = default; };
  template<class U> struct Fr { int n; T t() const; U u() const; friend auto operator<=>(const Fr& a, const Fr& b) requires requires { a.t().m; b.u().m; } = default; };
  template<class U> requires requires(U u) { u.m; }
  struct Head { int n; T t() const; U u() const; auto operator<=>(const Head& w) const requires requires { w.t().m; w.u().m; } = default; };
};
template<class T> struct Partial;
template<class T> struct Partial<T*> { int n; T t() const; auto operator<=>(const Partial& w) const requires requires { w.t().m; } = default; };
static_assert(all<Outer<Y>::In> == 7 && all<Outer<N>::In> == 0);
static_assert(all<Outer<Y>::Tmpl<Y>> == 7 && all<Outer<Y>::Tmpl<N>> == 0 && all<Outer<N>::Tmpl<Y>> == 0);
static_assert(all<Outer<Y>::Fr<Y>> == 7 && all<Outer<Y>::Fr<N>> == 0 && all<Outer<N>::Fr<Z>> == 0);
static_assert(all<Outer<Y>::Head<Y>> == 7 && all<Outer<N>::Head<Y>> == 0);
static_assert(all<Partial<Y*>> == 7 && all<Partial<N*>> == 0);

// Local classes of a function template and of a generic lambda in one.
template<class T> constexpr int local(T) {
  struct L { int n; T t() const; auto operator<=>(const L& w) const requires requires { w.t().m; } = default; };
  return all<L>;
}
template<class T> constexpr int in_lambda(T t) {
  return [](auto u) {
    struct L { int n; T t() const; decltype(u) x() const; auto operator<=>(const L& w) const requires requires { w.t().m; w.x().m; } = default; };
    return all<L>;
  }(t);
}
static_assert(local(Y()) == 7 && local(N()) == 0);
static_assert(in_lambda(Y()) == 7 && in_lambda(N()) == 0);

// A base's member, a pack, a lambda in the clause.
struct M { int m; auto operator<=>(const M&) const = default; };
struct E { auto operator<=>(const E&) const = default; };
template<class T> struct Derived : T { auto operator<=>(const Derived& w) const requires requires { w.m; w.T::m; } = default; };
template<class... T> struct Fold { int n; template<class U> U t() const; auto operator<=>(const Fold& w) const requires (requires { w.template t<T>().m; } && ...) = default; };
template<class T> struct Lambda { int n; auto operator<=>(const Lambda& w) const requires ([](auto q) { return sizeof(q); }(sizeof(w)) == sizeof(sizeof 0) && T::v) = default; };
static_assert(all<Derived<M>> == 7 && all<Derived<E>> == 0);
static_assert(all<Fold<Y, Y>> == 7 && all<Fold<Y, N>> == 0 && all<Fold<>> == 7);
static_assert(all<Lambda<Y>> == 7 && all<Lambda<N>> == 0);

// No implicit `==`: one is written, or the `<=>` is a template (not
// defaulted).
template<class T> struct Written {
  int n; T t() const;
  auto operator<=>(const Written& w) const requires requires { w.t().m; } = default;
  bool operator==(const Written& w) const requires (!requires { w.t().m; }) = default;
};
template<class T> struct Template {
  int n; T t() const;
  template<class U> requires requires(U u) { u.n; }
  auto operator<=>(const U& w) const requires requires { w.t().m; } { return n <=> w.n; }
};
template<class T> struct None { int n; auto operator<=>(const None& w) const = default; };
static_assert(all<Written<Y>> == 4 && all<Written<N>> == 3);
static_assert(all<Template<Y>> == 4 && all<Template<N>> == 0);
static_assert(all<None<Y>> == 7);

// No implicit `==` either: the `<=>` is defaulted outside its class, so not
// "in the member-specification". (g++ 13 and 14 declare one.)
template<class T> struct RO { int n; T t() const; std::strong_ordering operator<=>(const RO& w) const requires requires { w.t().m; }; };
template<class T> std::strong_ordering RO<T>::operator<=>(const RO& v) const requires requires { v.t().m; } = default;
static_assert(all<RO<Y>> == 4 && all<RO<N>> == 0);

// Two defaulted `<=>`: an implicit `==` "for each", with its own one's
// clause. (g++ 13 to 16 declare one only for the first `<=>`.)
template<class T> struct Two {
  int n; T t() const;
  auto operator<=>(const Two& w) const requires requires { w.t().m; } = default;
  friend auto operator<=>(const Two& a, const Two& b) requires (!requires { b.t().m; }) && requires { a.n; } = default;
};
template<class T> struct TwoFriends {
  int n; T t() const;
  friend auto operator<=>(const TwoFriends& a, const TwoFriends& b) requires (!requires { b.t().m; }) && requires { a.n; } = default;
  friend auto operator<=>(TwoFriends x, TwoFriends y) requires requires { x.t().m; y.n; } = default;
};
static_assert(all<Two<Y>> == 7 && all<Two<N>> == 7);
static_assert(all<TwoFriends<Y>> == 7 && all<TwoFriends<N>> == 7);

// The order of the checks does not matter: each function has an answer of
// its own.
template<class T> struct First { int n; auto operator<=>(const First& w) const requires requires { w.n; } = default; };
static_assert(requires(First<int> a) { a == a; } && requires(First<int> a) { a < a; });
static_assert(requires(First<long> a) { a < a; } && requires(First<long> a) { a == a; });

// The values, for `!=` and with the operands reversed.
template<class T> struct W { T n; constexpr auto operator<=>(const W& w) const requires requires { w.n; } = default; };
template<class T> struct F { T n; friend constexpr auto operator<=>(const F& a, const F& b) requires requires { a.n; b.n; } = default; };
struct D : W<int> {};
struct C { F<int> f; constexpr operator F<int>() const { return f; } };
static_assert(W<int>{1} == W<int>{1} && !(W<int>{1} == W<int>{2}) && W<int>{1} != W<int>{2} && W<int>{1} < W<int>{2});
static_assert(F<int>{1} == F<int>{1} && !(F<int>{1} == F<int>{2}) && F<int>{1} != F<int>{2} && F<int>{1} < F<int>{2});
static_assert(D{{1}} == W<int>{1} && W<int>{1} == D{{1}} && W<int>{2} != D{{1}});
static_assert(C{{1}} == F<int>{1} && F<int>{1} == C{{1}} && F<int>{2} != C{{1}});
