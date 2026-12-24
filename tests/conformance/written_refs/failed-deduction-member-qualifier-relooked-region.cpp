// The rows of a failed deduction stay inside the recorded region of its key
// when the first name of a qualifier was found at the definition and again in
// the class of the object. The dump runs the check that stopped the compiler
// here ("row entry is outside its recorded region", WP-6380; cured by WP-6088).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-member-qualifier-relooked-region.refs

template <class T> T dv() noexcept;
struct Z { int size; };
namespace N {
template <class X> struct W { int size; };
using P = W<int>;
}
struct S : Z { struct N { template <class X> using W = Z; using P = Z; }; };

// The access is valid through the class's own `N`; the deduction fails behind it.
template <class T> auto id(int) -> decltype(dv<T *>()->N::template W<int>::~W<int>(), T::nope);
template <class T> char id(...);
static_assert(sizeof(id<S>(0)) == 1);
template <class T> auto name(int) -> decltype(dv<T *>()->N::P::~P(), T::nope);
template <class T> char name(...);
static_assert(sizeof(name<S>(0)) == 1);

// The member itself is not in the class's `N`.
struct None : Z { struct N {}; };
template <class T> auto member(int) -> decltype(dv<T *>()->N::size, 0);
template <class T> char member(...);
static_assert(sizeof(member<None>(0)) == 1);
