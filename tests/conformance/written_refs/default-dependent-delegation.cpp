// A dependent child default can wait while its parent's substitution completes.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: default-dependent-delegation.refs

template<class, class> struct Same { static constexpr bool value = false; };
template<class T> struct Same<T, T> { static constexpr bool value = true; };
template<bool, class> struct Gate {};
template<class T> struct Gate<true, T> { using type = T; };
template<class, class> struct Invoke {};
template<class R> struct Function {
  template<class F, bool Self = Same<F, Function>::value>
  using Decay = typename Gate<!Self, F>::type;
  template<class F, class D = Decay<F>, class I = Invoke<D&, R>>
  struct Callable {};
  template<class F, class = Callable<F>> Function(F);
};

struct Fixed { using type = long; };
template<class, class> struct Pair {};
template<class T, class R, class V = Pair<typename R::type, typename T::type>>
using Mixed = V;
template<class T, class V = Mixed<T, Fixed>> struct MixedParent {};

template<class T, class R, class V = typename R::type> using Settled = V;
template<class T, class V = Settled<T, Fixed>> struct SettledParent {};
template<class T> struct Use {
  MixedParent<T> mixed;
  SettledParent<T> settled;
};
