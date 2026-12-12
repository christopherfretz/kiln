// A non-dependent `decltype(e)::` qualifier head naming a class (including
// through alias/cv sugar or chained qualifiers) is bound at the definition like
// `O::`: failed SFINAE deduction, alias template, and class template
// default-argument attempts whose failure sits inside a following bound
// template-id's arguments commit the same Failed keys as the `O::` spelling
// (spec/ast.md §18.14.12, [temp.deduct.general]/8, WP-5007).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: qualified-dependent-id-decltype.refs

namespace lib {
struct O {
  struct Nested {
    template <class T> struct In { using type = T; };
  };
  template <class T> struct In { using type = T; };
  template <class T> struct Mid {
    struct Deep { using type = T; };
  };
};
using AliasO = const O;
O mk();
AliasO mk_alias();
} // namespace lib

namespace lib {
template <class C> int u(C &&, typename O::template In<typename C::iterator>::type * = nullptr) { return 1; }
int u(...) { return 2; }
int use_u() { return u(1); }

template <class C> int d(C &&, typename decltype(mk())::template In<typename C::iterator>::type * = nullptr) { return 1; }
int d(...) { return 2; }
int use_d() { return d(1); }

template <class C> int ds(C &&, typename decltype(mk_alias())::template In<typename C::iterator>::type * = nullptr) { return 1; }
int ds(...) { return 2; }
int use_ds() { return ds(1); }

template <class C> int dc(C &&, typename decltype(mk())::Nested::template In<typename C::iterator>::type * = nullptr) { return 1; }
int dc(...) { return 2; }
int use_dc() { return dc(1); }

template <class C> int dm(C &&, typename decltype(mk())::template Mid<typename C::iterator>::Deep::type * = nullptr) { return 1; }
int dm(...) { return 2; }
int use_dm() { return dm(1); }

template <class C> using iter_d = typename decltype(mk())::template In<typename C::iterator>::type;
template <class C> int ad(C &&, iter_d<C> * = nullptr) { return 1; }
int ad(...) { return 2; }
int use_ad() { return ad(1); }

template <class C, class = typename decltype(mk())::template In<typename C::iterator>::type> struct WD {};
template <class C> int wd(C &&, WD<C> * = nullptr) { return 1; }
int wd(...) { return 2; }
int use_wd() { return wd(1); }

template <class C> int dep_d(C &&c, typename decltype(c)::template In<typename C::iterator>::type * = nullptr) { return 1; }
int dep_d(...) { return 2; }
int use_dep_d() { return dep_d(O{}); }
} // namespace lib
