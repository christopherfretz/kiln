// The first name of a destructor name's qualifier is looked up in the class of
// the substituted object first, also where the access is a noexcept operand in a
// concept, a constraint that chooses an overload, or a return type: `N` is
// `S::N` and `B` is `S`, whose destructor does not throw (WP-5792, WP-6274).
//@ std: c++20
//@ min-oracle: 22
template <class T> T dv() noexcept;
namespace N { struct B {}; }
struct S { struct N { typedef S B; }; };
struct Empty { struct N {}; };
template <class T> concept C = noexcept(dv<T &>().N::B::~B());
static_assert(C<S>);
static_assert(!C<Empty>);
template <class T> requires (noexcept(dv<T &>().N::B::~B())) char (&fn(int))[2];
template <class T> char fn(...);
static_assert(sizeof(fn<S>(0)) == 2);
static_assert(sizeof(fn<Empty>(0)) == 1);
template <class T> auto ret(int) -> decltype(dv<T &>().N::B::~B(), 0);
template <class T> char ret(...);
static_assert(sizeof(ret<S>(0)) == sizeof(int));
static_assert(sizeof(ret<Empty>(0)) == 1);
