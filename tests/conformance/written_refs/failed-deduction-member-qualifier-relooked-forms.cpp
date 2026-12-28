// The rows of failed-deduction-member-qualifier-relooked.cpp in the forms where
// the key's region is not the one of a single declaration, or where the row is
// not the plain one (spec/ast.md §18.14.11).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-member-qualifier-relooked-forms.refs

template <class T> T dv() noexcept;
struct A { int size; };
struct Z { int size; };
struct S : A { using A = Z; };

// A template declared twice.
template <class T> auto twice(int) -> decltype(dv<T *>()->A::size);
template <class T> auto twice(int) -> decltype(dv<T *>()->A::size) { return 0; }
template <class T> char twice(...);
static_assert(sizeof(twice<S>(0)) == 1);
// The default argument is on the second declaration, so the region of the key
// has a part that only this one adds.
template <class T, class U> int later(int);
template <class T, class U = decltype(dv<T *>()->A::size)> int later(int);
template <class T> char later(...);
static_assert(sizeof(later<S>(0)) == 1);
// A member template defined outside its class.
struct Out {
  template <class T> static auto m(int) -> decltype(dv<T *>()->A::size);
  template <class T> static char m(...);
};
template <class T> auto Out::m(int) -> decltype(dv<T *>()->A::size) { return 0; }
static_assert(sizeof(Out::m<S>(0)) == 1);

// The deduction fails at the destructor name, which the definition resolved.
struct Inner { struct B {}; };
namespace N { using B = Inner::B; }
struct SN : N::B { struct N { using B = Z; }; };
template <class T> auto dtor(int) -> decltype(dv<T *>()->N::B::~B());
template <class T> char dtor(...);
static_assert(sizeof(dtor<SN>(0)) == 1);

// `Q` is another class in `SQ`, and its `B` is the inherited one, the one that
// the definition found: a row with the entry's own entity and a naming class.
struct Q { struct B { int size; }; };
struct SQ : Q::B { struct Q : ::Q {}; };
template <class T> auto same(int) -> decltype(dv<T *>()->Q::B::~B(), T::nope);
template <class T> char same(...);
static_assert(sizeof(same<SQ>(0)) == 1);
