// WP-4672: a parked overload-set call that stays dependent inside a dependent
// alias records SUBST_DEPENDENT and registers its rebuilt node, so withheld
// alias children omit spurious parent DefaultArg -> Alias edges while
// concrete bindings and later instantiations remain tracked.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-dependent-parked-call.refs

#ifndef REBIND
#define REBIND 0
#endif

template <class T>
T&& declval() noexcept;

template <class T>
T&& forward_ref(T& x) noexcept;

struct Fixed {
#if REBIND
  using type = long;
#else
  using type = int;
#endif
};

template <class T>
int tag_of(T*);
#if REBIND
long tag_of(long*);
#endif

template <class T>
int probe(T&);

namespace ns {
struct Item {};
#if REBIND
long probe(Item&);
#endif
} // namespace ns

struct ConcreteSeq {
  void generate(int*, int*);
};

template <class S>
using GenerateCheck =
    decltype(declval<S&>().generate(declval<int*>(), declval<int*>()));

template <class S, class R, class Check = GenerateCheck<S>>
using IfSeedSeq = R;

template <class S, class R>
using MixedCheck = decltype(
    declval<S&>().generate(declval<int*>(), declval<int*>()),
    tag_of(declval<typename R::type*>()));

template <class S, class R, class Check = MixedCheck<S, R>>
using IfMixed = R;

template <class T>
using ForwardRef = decltype(forward_ref<T>(declval<T&>()));

template <class T, class Ref = ForwardRef<T>>
struct Wrapper {};

template <class S>
using AdlCheck = decltype(probe(declval<S&>()));

template <class T>
struct Owner {
  template <class U>
  int pick();
  template <class U>
  long pick(int);

  template <class U>
  using PickCheck = decltype(declval<Owner&>().template pick<U>());

  template <class U, class P = PickCheck<U>>
  struct Holder {};

  template <class U>
  void touch(Holder<U>);
};

template <class T>
struct UseDependent {
  IfSeedSeq<T, int> seed;
  IfMixed<T, Fixed> mixed;
  Wrapper<T> wrap;
};

template <class T>
struct UseAdl {
  using R = AdlCheck<T>;
};

using ConcreteSeed = IfSeedSeq<ConcreteSeq, int>;
using ConcreteAdl = UseAdl<ns::Item>::R;
