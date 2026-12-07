// Failed attempts set `at=` for single-candidate overload failures across ADL,
// qualified static member, and non-static member calls
// ([temp.deduct.general]/8, [over.match.viable]/4).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-attempt-single-overload.refs

template<class...> using void_t = void;
template<class T> T &&declval();

namespace n {
struct Good {};
struct Bad {
  static int accept(Good);
  int apply(Good);
  int mutate();
};
int take(Good);
} // namespace n

template<class T, class = void>
struct CanTakeAdl { static constexpr bool value = false; };
template<class T>
struct CanTakeAdl<T, void_t<decltype(take(T{}))>> {
  static constexpr bool value = true;
};

template<class T, class = void>
struct CanAcceptStatic { static constexpr bool value = false; };
template<class T>
struct CanAcceptStatic<T, void_t<decltype(T::accept(n::Bad{}))>> {
  static constexpr bool value = true;
};

template<class T, class = void>
struct CanApplyMember { static constexpr bool value = false; };
template<class T>
struct CanApplyMember<T, void_t<decltype(declval<T>().apply(n::Bad{}))>> {
  static constexpr bool value = true;
};

template<class T, class = void>
struct CanMutateConst { static constexpr bool value = false; };
template<class T>
struct CanMutateConst<T, void_t<decltype(declval<const T &>().mutate())>> {
  static constexpr bool value = true;
};

static_assert(!CanTakeAdl<n::Bad>::value);
static_assert(!CanAcceptStatic<n::Bad>::value);
static_assert(!CanApplyMember<n::Bad>::value);
static_assert(!CanMutateConst<n::Bad>::value);
