//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-constexpr-body-closed-grammar-charge.refs
// WP-4996: ConstexprBody R2 fails closed for overloaded declval-like callees
// (SFINAE on noexcept(W<T>()) or P<T>::value, two templates joined by using-
// declarations, two-template name in argument position), callees with a
// defaulted function parameter, member-call spelling (.operator()(...)), and
// functors with template, using-declared, or base-only operator().

template <class T, T v>
struct IC {
  static constexpr T value = v;
};

template <class T>
T &&declval() noexcept;

void probe_fn(int) noexcept;
void probe_fn(long);

template <bool B, class T = void>
struct EI {};
template <class T>
struct EI<true, T> {
  using type = T;
};

template <bool B, class A, class C>
struct CondT {
  using type = A;
};
template <class A, class C>
struct CondT<false, A, C> {
  using type = C;
};

template <class T>
struct InnerCtor {
  template <class U = T>
  InnerCtor() noexcept(noexcept(probe_fn(declval<U>())));
};
template <class T>
struct WrapCtor {
  InnerCtor<T> m;
};

struct Tag {};

struct PlainFn {
  void operator()(int) const noexcept;
  void operator()(long) const noexcept;
};

// 1. Two overloaded g templates selected by EI<noexcept(WrapCtor<T>()), T &&>
template <class T>
auto ov_g() noexcept -> typename EI<noexcept(WrapCtor<T>()), T &&>::type;
template <class T>
auto ov_g() -> typename EI<!noexcept(WrapCtor<T>()), T &&>::type;

template <class F, class T>
constexpr bool nt_ov_g(Tag) {
  return noexcept(declval<F>()(ov_g<T>()));
}
template <class T>
struct UseOvG : IC<bool, nt_ov_g<const PlainFn &, T>(Tag{})> {};
static_assert(UseOvG<int>::value);
static_assert(!UseOvG<long>::value);

// 2. Simpler variant with P<T>::value
template <class T>
struct ValFlag {
  static constexpr bool value = noexcept(probe_fn(declval<T>()));
};
template <class T>
auto ov_p() noexcept -> typename EI<ValFlag<T>::value, T &&>::type;
template <class T>
auto ov_p() -> typename EI<!ValFlag<T>::value, T &&>::type;

template <class F, class T>
constexpr bool nt_ov_p(Tag) {
  return noexcept(declval<F>()(ov_p<T>()));
}
template <class T>
struct UseOvP : IC<bool, nt_ov_p<const PlainFn &, T>(Tag{})> {};
static_assert(UseOvP<int>::value);
static_assert(!UseOvP<long>::value);

// 3. Two templates in different namespaces joined by using-declarations
namespace ns_a {
template <class T>
auto u_g() noexcept -> typename EI<noexcept(WrapCtor<T>()), T &&>::type;
}
namespace ns_b {
template <class T>
auto u_g() -> typename EI<!noexcept(WrapCtor<T>()), T &&>::type;
}
using ns_a::u_g;
using ns_b::u_g;

template <class F, class T>
constexpr bool nt_using_g(Tag) {
  return noexcept(declval<F>()(u_g<T>()));
}
template <class T>
struct UseUsingG : IC<bool, nt_using_g<const PlainFn &, T>(Tag{})> {};
static_assert(UseUsingG<int>::value);
static_assert(!UseUsingG<long>::value);

// 4. Callee with a defaulted function parameter
struct DefArgObj {
  DefArgObj() noexcept;
  DefArgObj(int);
};
template <class T>
T &&def_parm_g(
    DefArgObj = typename CondT<noexcept(WrapCtor<T>()), DefArgObj, int>::type()) noexcept;

template <class F, class T>
constexpr bool nt_def_parm_g(Tag) {
  return noexcept(declval<F>()(def_parm_g<T>()));
}
template <class T>
struct UseDefParmG : IC<bool, nt_def_parm_g<const PlainFn &, T>(Tag{})> {};
static_assert(UseDefParmG<int>::value);
static_assert(!UseDefParmG<long>::value);

// 5. Two-template name as an explicit argument (object is single declval)
template <class T>
auto arg_h() noexcept -> typename EI<noexcept(WrapCtor<T>()), T &&>::type;
template <class T>
auto arg_h() -> typename EI<!noexcept(WrapCtor<T>()), T &&>::type;
struct TwoArgFn {
  void operator()(int, int) const noexcept;
  void operator()(int, long) const noexcept;
};
template <class F, class T>
constexpr bool nt_arg_h(Tag) {
  return noexcept(declval<F>()(declval<int>(), arg_h<T>()));
}
template <class T>
struct UseArgH : IC<bool, nt_arg_h<const TwoArgFn &, T>(Tag{})> {};
static_assert(UseArgH<int>::value);
static_assert(!UseArgH<long>::value);

// 6. Member-call spelling: declval<F>().operator()(declval<T>())
template <class F, class T>
constexpr bool nt_memcall(Tag) {
  return noexcept(declval<F>().operator()(declval<T>()));
}
template <class T>
struct UseMemCall : IC<bool, nt_memcall<const PlainFn &, T>(Tag{})> {};
static_assert(UseMemCall<int>::value);
static_assert(UseMemCall<long>::value);

// 7. Functor with a template operator()
struct TmplOpFn {
  template <class X>
  void operator()(X) const noexcept;
};
template <class F, class T>
constexpr bool nt_functor(Tag) {
  return noexcept(declval<F>()(declval<T>()));
}
template <class F, class T>
struct UseFunctor : IC<bool, nt_functor<F, T>(Tag{})> {};
static_assert(UseFunctor<const TmplOpFn &, int>::value);

// 8. Functor with a using-declared operator()
struct BaseOpFn {
  void operator()(int) const noexcept;
};
struct UsingOpFn : BaseOpFn {
  using BaseOpFn::operator();
};
static_assert(UseFunctor<const UsingOpFn &, int>::value);

// 9. Functor with operator() only in a base class
struct InheritedOpFn : BaseOpFn {};
static_assert(UseFunctor<const InheritedOpFn &, int>::value);
