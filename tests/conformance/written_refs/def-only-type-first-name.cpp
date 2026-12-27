// The written-reference table (spec/ast.md §18.16.9), the first name of the
// qualifier of a member access in a template, where it names a type by a plain
// name and the object is of dependent type or of a member or local class of the
// template: `def-only=` gives what the definition found and says that an
// instantiation looks the name up again. `K<int>` and `Two` have an `AL` of
// their own: that is a row of the specialization. `K<char>` and `One` have
// none, so there is no such row and the definition's name stands. The
// instantiation keeps the template of a template-id: no `def-only=`. A name
// that the object's class provides at the definition (`Base` in `own`) has
// none either. Without the `AL` in `Rd`: def-only-type-first-name-gone.cpp.
//@ args: --target=x86_64-unknown-linux-gnu
//@ written-refs: def-only-type-first-name.refs
namespace legacy {
struct Base { int m(); };
struct OB { long m(); };
using AL = Base;
template <class U> struct TB { int k(); };
template <class U> using AT = TB<U>;
struct Rd { using AL = OB; };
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
static_assert(same<decltype(legacy::Q<int>::arrow(nullptr)), long>);
static_assert(same<decltype(legacy::Q<char>::dot({})), int>);
static_assert(same<decltype(legacy::Q<int>::dot({})), long>);
static_assert(same<decltype(legacy::Q<char>::own({})), int>);
static_assert(same<decltype(legacy::Q<int>::own({})), int>);
static_assert(same<decltype(legacy::O<char>::spec(nullptr)), int>);
static_assert(same<decltype(legacy::O<int>::spec(nullptr)), long>);
static_assert(same<decltype(legacy::O<char>::member(nullptr)), int>);
static_assert(same<decltype(legacy::O<int>::member(nullptr)), long>);
static_assert(same<decltype(legacy::arrow((One *)nullptr)), int>);
static_assert(same<decltype(legacy::arrow((Two *)nullptr)), long>);
static_assert(same<decltype(legacy::dot(One())), int>);
static_assert(same<decltype(legacy::dot(Two())), long>);
static_assert(same<decltype(legacy::local(One())), int>);
static_assert(same<decltype(legacy::local(Two())), long>);
static_assert(same<decltype(legacy::id(One())), int>);
static_assert(same<decltype(legacy::id(Two())), int>);
