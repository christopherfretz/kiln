// Failed substitution keys record `fail=sema_ovl_no_viable_function_in_call`
// (and leave the callee unresolved) for an arity-non-viable sole-candidate ADL
// call to a function with an undeduced return type, while viable arity records
// `fail=sema_auto_fn_used_before_defined`, and an inaccessible dependent static
// member call records `fail=sema_access_member`.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-attempt-sole-auto-arity.refs

template<class...> using void_t = void;

namespace n {
struct K {};
auto f(const K &, int);
} // namespace n

struct W {
private:
  static int k(const n::K &, int);
};

template<class T, class = void>
struct BadArityAuto { static constexpr bool value = false; };
template<class T>
struct BadArityAuto<T, void_t<decltype(f(T{}))>> {
  static constexpr bool value = true;
};

template<class T, class = void>
struct GoodArityAuto { static constexpr bool value = false; };
template<class T>
struct GoodArityAuto<T, void_t<decltype(f(T{}, 1))>> {
  static constexpr bool value = true;
};

template<class T, class = void>
struct PrivateStaticWrongArity { static constexpr bool value = false; };
template<class T>
struct PrivateStaticWrongArity<T, void_t<decltype(T::k(n::K{}))>> {
  static constexpr bool value = true;
};

static_assert(!BadArityAuto<n::K>::value);
static_assert(!GoodArityAuto<n::K>::value);
static_assert(!PrivateStaticWrongArity<W>::value);
