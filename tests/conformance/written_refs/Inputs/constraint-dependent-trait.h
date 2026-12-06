namespace N { struct X {}; }
template<class T> concept HasBar = requires(T t) { bar(t); };
template<class T> struct EnumTrait {
  enum { value = HasBar<T> };
};
template<class T> struct ImplicitTrait {
  enum { first = HasBar<T>, value, fixed = 1 };
};
template<class T> struct FunctionTrait {
  static constexpr bool f() { return HasBar<T>; }
};
template<bool, class Yes, class No> struct Cond { using type = No; };
template<class Yes, class No> struct Cond<true, Yes, No> { using type = Yes; };
struct Yes { static constexpr bool value = true; };
struct No { static constexpr bool value = false; };
template<class T> struct BaseTrait : Cond<HasBar<T>, Yes, No>::type {};

template<class T> requires (static_cast<bool>(EnumTrait<T>::value)) int e(T);
template<class T> requires (ImplicitTrait<T>::value == 2) int i(T);
template<class T> requires (FunctionTrait<T>::f()) int f(T);
template<class T> requires (BaseTrait<T>::value) int b(T);
#ifdef PROOF
namespace N { void bar(X); }
#endif
#ifdef WARM
constexpr int warm_traits = static_cast<int>(EnumTrait<N::X>::value) +
    ImplicitTrait<N::X>::value + FunctionTrait<N::X>::f() + BaseTrait<N::X>::value;
#endif
template<class T> concept E = requires(T t) { e(t); };
template<class T> concept I = requires(T t) { i(t); };
template<class T> concept F = requires(T t) { f(t); };
template<class T> concept B = requires(T t) { b(t); };
template<class T> concept Nested = requires { requires FunctionTrait<T>::f(); };
template<bool> struct OnlyTrue;
template<> struct OnlyTrue<true> { using type = int; };
template<class T> concept TypeArg = requires {
  typename OnlyTrue<FunctionTrait<T>::f()>::type;
};
template<class T> concept Unevaluated = requires { FunctionTrait<T>::f(); };
static_assert(Unevaluated<N::X>);
#ifdef PROOF
static_assert(E<N::X> && I<N::X> && F<N::X> && B<N::X>);
static_assert(Nested<N::X> && TypeArg<N::X>);
#else
static_assert(!E<N::X> && !I<N::X> && !F<N::X> && !B<N::X>);
static_assert(!Nested<N::X> && !TypeArg<N::X>);
#endif

template<class T> struct StableTrait : Yes {
  enum { fixed = 1 };
  static constexpr bool f() {
    bool result = true;
    return result;
  }
};
template<class T> struct OwnMemberTrait : Cond<HasBar<T>, Yes, No>::type {
  static constexpr bool own = true;
};
template<class T> concept Stable =
    static_cast<bool>(StableTrait<T>::fixed) && StableTrait<T>::f() &&
    StableTrait<T>::value && OwnMemberTrait<T>::own && (ImplicitTrait<T>::fixed == 1);
static_assert(Stable<N::X>);
