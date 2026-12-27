// The other half of def-only-type-first-name.cpp: `Rd` has no `AL` (and an
// unrelated member in its place). The definition's rows and their `def-only=`
// are the same, the rows of the specializations for `AL` are gone, and each
// member is the one that the definition found.
//@ args: --target=x86_64-unknown-linux-gnu
//@ written-refs: def-only-type-first-name-gone.refs
namespace legacy {
struct Base { constexpr int m() const { return 1; } };
struct OB { constexpr int m() const { return 2; } };
using AL = Base;
template <class U> struct TB { constexpr int k() const { return 1; } };
template <class U> using AT = TB<U>;
struct Rd { using XL = OB; };
template <class T> struct Q {
  struct K : Base {};
  static constexpr int arrow(const K *k) { return k->AL::m(); }
  static constexpr int dot(K k) { return k.AL::m(); }
  static constexpr int own(K k) { return k.Base::m(); }
};
template <> struct Q<int>::K : Base, OB, Rd {};
template <class T> struct A : Base {};
template <class T> struct M { struct Z : Base {}; };
template <class T> struct O {
  static constexpr int spec(const A<T> *k) { return k->AL::m(); }
  static constexpr int member(const typename M<T>::Z *k) { return k->AL::m(); }
};
template <> struct A<int> : Base, OB, Rd {};
template <> struct M<int>::Z : Base, OB, Rd {};
template <class T> constexpr int arrow(const T *t) { return t->AL::m(); }
template <class T> constexpr int dot(T t) { return t.AL::m(); }
template <class T> constexpr int local(T) { struct L : T {} l; return l.AL::m(); }
template <class T> constexpr int id(T t) { return t.template AT<int>::k(); }
}
struct One : legacy::Base, legacy::TB<int> {};
struct Two : legacy::Base, legacy::OB, legacy::Rd, legacy::TB<int> {};
constexpr legacy::Q<char>::K kc;
constexpr legacy::Q<int>::K ki;
constexpr legacy::A<char> ac;
constexpr legacy::A<int> ai;
constexpr legacy::M<char>::Z zc;
constexpr legacy::M<int>::Z zi;
constexpr One one;
constexpr Two two;
static_assert(legacy::Q<char>::arrow(&kc) == 1 && legacy::Q<int>::arrow(&ki) == 1);
static_assert(legacy::Q<char>::dot(kc) == 1 && legacy::Q<int>::dot(ki) == 1);
static_assert(legacy::Q<char>::own(kc) == 1 && legacy::Q<int>::own(ki) == 1);
static_assert(legacy::O<char>::spec(&ac) == 1 && legacy::O<int>::spec(&ai) == 1);
static_assert(legacy::O<char>::member(&zc) == 1 && legacy::O<int>::member(&zi) == 1);
static_assert(legacy::arrow(&one) == 1 && legacy::arrow(&two) == 1);
static_assert(legacy::dot(one) == 1 && legacy::dot(two) == 1);
static_assert(legacy::local(one) == 1 && legacy::local(two) == 1);
static_assert(legacy::id(one) == 1 && legacy::id(two) == 1);
