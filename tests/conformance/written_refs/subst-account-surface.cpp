// WP-4245 §0, §2.2, D9 (updated by WP-4255, WP-4256): completeness accounts
// bind designators (`PDesig`) and TTP parameter heads (`PTtp`) with
// `unaccounted=0`, while failing closed (`unaccounted > 0`) on remaining
// known sites (member-pointer qualifiers and discarded `if constexpr` branches).
// Macro-spelled arguments also bind with `unaccounted=0` (WP-4456).
//@ written-refs: subst-account-surface.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template <class...> using void_t = void;
struct Agg {
  int a;
};
struct S {
  struct X {};
  static constexpr int k = 1;
};

// Designator in argument: keyed row -> unaccounted=0 (WP-4256).
template <class T, class = void> struct PDesig {
  static constexpr int v = 0;
};
template <class T> struct PDesig<T, void_t<decltype(Agg{.a = T::k})>> {
  static constexpr int v = 1;
};

// Member-pointer qualifier: nns 'X' missing row -> unaccounted >= 1.
template <class T, class = void> struct PMemPtr {
  static constexpr int v = 0;
};
template <class T> struct PMemPtr<T, void_t<int T::X::*>> {
  static constexpr int v = 1;
};

// Macro-spelled argument: keyed row -> unaccounted=0 (WP-4456).
#define DEP_X(T) typename T::X
template <class T, class = void> struct PMacro {
  static constexpr int v = 0;
};
template <class T> struct PMacro<T *, void_t<DEP_X(T)>> {
  static constexpr int v = 1;
};

// TTP head substituted under PartialMatch key scope -> unaccounted=0 (WP-4255).
template <S::X *> struct Holder {};
template <class T, class Q> struct PTtp {
  static constexpr int v = 0;
};
template <class T, template <typename T::X *> class TT>
struct PTtp<T, TT<nullptr>> {
  static constexpr int v = 1;
};

// Discarded if constexpr branch in lambda: over-reported in stage 1 (D9).
template <class T, class = void> struct PIfConstexpr {
  static constexpr int v = 0;
};
template <class T>
struct PIfConstexpr<T, decltype([] {
                      if constexpr (false) {
                        return T::k;
                      } else {
                        return 0;
                      }
                    }(),
                                void())> {
  static constexpr int v = 1;
};

static_assert(PDesig<S>::v == 1);
static_assert(PMemPtr<S>::v == 1);
static_assert(PMacro<S *>::v == 1);
static_assert(PTtp<S, Holder<nullptr>>::v == 1);
static_assert(PIfConstexpr<S>::v == 1);
