// Failed unqualified/ADL call lookup inside a substitution key carries a
// complete route set naming every non-viable candidate found by ordinary
// lookup and argument-dependent lookup (spec/ast.md §18.16.1).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-alias-adl-ord-routes.refs
int resolve(int);
namespace legacy {
struct S {};
struct W {};
int pick(double);
} // namespace legacy
int pick(int);
template<class T> T* arg();
template<class T> using R = decltype(resolve(arg<T>()));
template<class T> using P = decltype(pick(arg<T>()));
template<class...> using V = void;
template<class T, class = void> struct HasR { static constexpr bool value = false; };
template<class T> struct HasR<T, V<R<T>>> { static constexpr bool value = true; };
template<class T, class = void> struct HasP { static constexpr bool value = false; };
template<class T> struct HasP<T, V<P<T>>> { static constexpr bool value = true; };
static_assert(!HasR<legacy::S>::value);
static_assert(!HasP<legacy::W>::value);
