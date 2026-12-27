// The other half of def-only-type-first-name.cpp: `Rd` has no `AL` (and an
// unrelated member in its place). The definition's rows and their `def-only=`
// are the same, the rows of the specializations for `AL` are gone, and each
// member is the one that the definition found.
//@ args: --target=x86_64-unknown-linux-gnu
//@ written-refs: def-only-type-first-name-gone.refs
namespace legacy {
struct Base { int m(); };
struct OB { long m(); };
using AL = Base;
template <class U> struct TB { int k(); };
template <class U> using AT = TB<U>;
struct Rd { using XL = OB; };
template <class T> struct Q {
  struct K : Base {};
  static auto arrow(K *k) { return k->AL::m(); }
  static auto dot(K k) { return k.AL::m(); }
  static auto own(K k) { return k.Base::m(); }
};
template <> struct Q<int>::K : Base, OB, Rd {};
template <class T> struct A : Base {};
template <class T> struct M { struct Z : Base {}; };
template <class T> struct O {
  static auto spec(A<T> *k) { return k->AL::m(); }
  static auto member(typename M<T>::Z *k) { return k->AL::m(); }
};
template <> struct A<int> : Base, OB, Rd {};
template <> struct M<int>::Z : Base, OB, Rd {};
template <class T> auto arrow(T *t) { return t->AL::m(); }
template <class T> auto dot(T t) { return t.AL::m(); }
template <class T> auto local(T) { struct L : T {} l; return l.AL::m(); }
template <class T> auto id(T t) { return t.template AT<int>::k(); }
}
struct One : legacy::Base, legacy::TB<int> {};
struct Rt { template <class U> struct AT { long k(); }; };
struct Two : legacy::Base, legacy::OB, legacy::Rd, legacy::TB<int>, Rt, Rt::AT<int> {};
template <class T, class U> constexpr bool same = false;
template <class T> constexpr bool same<T, T> = true;
static_assert(same<decltype(legacy::Q<char>::arrow(nullptr)), int>);
static_assert(same<decltype(legacy::Q<int>::arrow(nullptr)), int>);
static_assert(same<decltype(legacy::Q<char>::dot({})), int>);
static_assert(same<decltype(legacy::Q<int>::dot({})), int>);
static_assert(same<decltype(legacy::Q<char>::own({})), int>);
static_assert(same<decltype(legacy::Q<int>::own({})), int>);
static_assert(same<decltype(legacy::O<char>::spec(nullptr)), int>);
static_assert(same<decltype(legacy::O<int>::spec(nullptr)), int>);
static_assert(same<decltype(legacy::O<char>::member(nullptr)), int>);
static_assert(same<decltype(legacy::O<int>::member(nullptr)), int>);
static_assert(same<decltype(legacy::arrow((One *)nullptr)), int>);
static_assert(same<decltype(legacy::arrow((Two *)nullptr)), int>);
static_assert(same<decltype(legacy::dot(One())), int>);
static_assert(same<decltype(legacy::dot(Two())), int>);
static_assert(same<decltype(legacy::local(One())), int>);
static_assert(same<decltype(legacy::local(Two())), int>);
static_assert(same<decltype(legacy::id(One())), int>);
static_assert(same<decltype(legacy::id(Two())), int>);
