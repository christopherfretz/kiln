// Through an alias template: a qualified dependent template-id in the alias's
// pattern (`iter_q`) and a qualified alias template-id as the qualifier
// (`::lib::id_t<...>::type`) commit the same keys as their unqualified twins
// (spec/ast.md §18.14.12, [temp.alias]/2, WP-4979).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: qualified-dependent-id-alias.refs

namespace lib {
template <class T> struct id { using type = T; };
template <class T> using id_t = id<T>;

template <class C> using iter_u = typename id<typename C::iterator>::type;
template <class C> using iter_q = typename ::lib::id<typename C::iterator>::type;
} // namespace lib

namespace lib {
template <class C> int au(C &&, iter_u<C> * = nullptr) { return 1; }
int au(...) { return 2; }
int use_au() { return au(1); }

template <class C> int aq(C &&, iter_q<C> * = nullptr) { return 1; }
int aq(...) { return 2; }
int use_aq() { return aq(1); }

template <class C> int tu(C &&, typename id_t<typename C::iterator>::type * = nullptr) { return 1; }
int tu(...) { return 2; }
int use_tu() { return tu(1); }

template <class C> int tq(C &&, typename ::lib::id_t<typename C::iterator>::type * = nullptr) { return 1; }
int tq(...) { return 2; }
int use_tq() { return tq(1); }
} // namespace lib
