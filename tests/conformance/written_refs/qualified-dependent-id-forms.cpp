// A qualified dependent template-id wrapping the failure in a return type, a
// type default template argument, a non-type default template argument, a
// decltype operand, as the parameter type itself, and in a non-type argument
// commits the same keys as the unqualified spelling (spec/ast.md §18.14.12,
// [temp.deduct.general]/8, WP-4979).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: qualified-dependent-id-forms.refs

namespace lib {
template <class T> struct id { using type = T; static constexpr int value = 1; };
template <class T> constexpr bool v = true;

// Return type.
template <class C> typename id<typename C::iterator>::type ru(C &&) { return {}; }
int ru(...) { return 2; }
int use_ru() { return ru(1); }
template <class C> typename ::lib::id<typename C::iterator>::type rq(C &&) { return {}; }
int rq(...) { return 2; }
int use_rq() { return rq(1); }

// Type default template argument.
template <class C, class = typename id<typename C::iterator>::type> int du(C &&) { return 1; }
int du(...) { return 2; }
int use_du() { return du(1); }
template <class C, class = typename ::lib::id<typename C::iterator>::type> int dq(C &&) { return 1; }
int dq(...) { return 2; }
int use_dq() { return dq(1); }

// Non-type default template argument naming a variable template.
template <class C, bool = v<typename id<typename C::iterator>::type>> int nu(C &&) { return 1; }
int nu(...) { return 2; }
int use_nu() { return nu(1); }
template <class C, bool = ::lib::v<typename ::lib::id<typename C::iterator>::type>> int nq(C &&) { return 1; }
int nq(...) { return 2; }
int use_nq() { return nq(1); }
} // namespace lib

namespace lib {
// A decltype operand: a qualified dependent template-id in an expression.
template <class C> int eu(C &&, decltype(id<typename C::iterator>::value) * = nullptr) { return 1; }
int eu(...) { return 2; }
int use_eu() { return eu(1); }
template <class C> int eq(C &&, decltype(::lib::id<typename C::iterator>::value) * = nullptr) { return 1; }
int eq(...) { return 2; }
int use_eq() { return eq(1); }

// The parameter type itself, and a direct `typename C::iterator` after it.
template <class C> int pu(C &&, id<typename C::iterator> * = nullptr) { return 1; }
int pu(...) { return 2; }
int use_pu() { return pu(1); }
template <class C> int pq(C &&, ::lib::id<typename C::iterator> * = nullptr) { return 1; }
int pq(...) { return 2; }
int use_pq() { return pq(1); }
template <class C> int iu(C &&, typename id<C>::type::iterator * = nullptr) { return 1; }
int iu(...) { return 2; }
int use_iu() { return iu(1); }
template <class C> int iq(C &&, typename ::lib::id<C>::type::iterator * = nullptr) { return 1; }
int iq(...) { return 2; }
int use_iq() { return iq(1); }

// A non-type argument: a failed `C::value` lookup, and a failure that is not
// a lookup at all (a non-constant division).
template <int N> struct nn { using type = int; };
template <class C> int vu(C &&, typename nn<C::value>::type * = nullptr) { return 1; }
int vu(...) { return 2; }
int use_vu() { return vu(1); }
template <class C> int vq(C &&, typename ::lib::nn<C::value>::type * = nullptr) { return 1; }
int vq(...) { return 2; }
int use_vq() { return vq(1); }
template <class C> int zu(C &&, typename nn<(C)300 / 0>::type * = nullptr) { return 1; }
int zu(...) { return 2; }
int use_zu() { return zu(1); }
template <class C> int zq(C &&, typename ::lib::nn<(C)300 / 0>::type * = nullptr) { return 1; }
int zq(...) { return 2; }
int use_zq() { return zq(1); }
} // namespace lib
