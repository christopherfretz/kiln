// Failed unqualified/ADL call lookup inside an alias template substitution key
// carries a complete empty route set (`routes=none`) when neither ordinary
// lookup nor any associated namespace finds a candidate (spec/ast.md §18.16.1).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-alias-adl-empty-routes.refs
namespace legacy { struct S {}; }
template<class T> T* arg();
template<class T> using R = decltype(resolve(arg<T>()));
template<class...> using V = void;
template<class T, class = void> struct H { static constexpr bool value = false; };
template<class T> struct H<T, V<R<T>>> { static constexpr bool value = true; };
static_assert(!H<legacy::S>::value);
