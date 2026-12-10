// Partial specialization matching and a class template default argument:
// a qualified dependent template-id wrapping the failure commits the same
// Failed PartialMatch and DefaultArg keys as the unqualified spelling
// (spec/ast.md §18.14.12, [temp.spec.partial.match]/2, WP-4979).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: qualified-dependent-id-partial.refs

namespace lib {
template <class T> struct id { using type = T; };

template <class T, class = void> struct SU { static constexpr int value = 0; };
template <class T> struct SU<T, typename id<typename T::iterator>::type *> { static constexpr int value = 1; };
template <class T, class = void> struct SQ { static constexpr int value = 0; };
template <class T> struct SQ<T, typename ::lib::id<typename T::iterator>::type *> { static constexpr int value = 1; };

template <class C, class = typename id<typename C::iterator>::type> struct WU {};
template <class C> int wu(C &&, WU<C> * = nullptr) { return 1; }
int wu(...) { return 2; }
template <class C, class = typename ::lib::id<typename C::iterator>::type> struct WQ {};
template <class C> int wq(C &&, WQ<C> * = nullptr) { return 1; }
int wq(...) { return 2; }
int use_w() { return wu(1) + wq(1); }
} // namespace lib

static_assert(lib::SU<int, void *>::value == 0, "");
static_assert(lib::SQ<int, void *>::value == 0, "");
