// A member access that fails behind its `->` without leaving an expression has
// the row of the `->` that was applied, one per `operator->` called
// (spec/ast.md §18.14.12, WP-6354).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-attempt-arrow-qualified.refs

template <class T> T dv() noexcept;
namespace N {
struct B { int size; };
template <class> struct W { int size; };
namespace M { struct B { int size; }; }
}
struct Base { int size; };
// Its `N` hides `::N` and has none of the members.
struct None : Base { struct N {}; };
struct Wrap { None *operator->(); };
struct Two { Wrap operator->(); };

// The destructor name fails.
template <class T> auto dtor(int) -> decltype(dv<T>()->N::B::~B(), 0);
template <class T> char dtor(...);
static_assert(sizeof(dtor<Wrap>(0)) == 1);
static_assert(sizeof(dtor<Two>(0)) == 1); // two rows, in the order of the calls
static_assert(sizeof(dtor<None *>(0)) == 1); // (builtin)
template <class T> auto dtor_id(int) -> decltype(dv<T>()->N::template W<int>::~W<int>(), 0);
template <class T> char dtor_id(...);
static_assert(sizeof(dtor_id<Wrap>(0)) == 1);

// A later component of the qualifier fails.
template <class T> auto mem(int) -> decltype(dv<T>()->N::B::size, 0);
template <class T> char mem(...);
static_assert(sizeof(mem<Wrap>(0)) == 1);
static_assert(sizeof(mem<None *>(0)) == 1);
template <class T> auto mem3(int) -> decltype(dv<T>()->N::M::B::size, 0);
template <class T> char mem3(...);
static_assert(sizeof(mem3<Wrap>(0)) == 1);
template <class T> auto mem_id(int) -> decltype(dv<T>()->N::template W<int>::size, 0);
template <class T> char mem_id(...);
static_assert(sizeof(mem_id<Wrap>(0)) == 1);

// The qualifier names a base class, and what follows is not in it.
template <class T> auto base(int) -> decltype(dv<T>()->Base::nope::size, 0);
template <class T> char base(...);
static_assert(sizeof(base<Wrap>(0)) == 1);

// A dependent qualifier.
template <class T> auto dep(int) -> decltype(dv<T>()->T::N::size, 0);
template <class T> char dep(...);
static_assert(sizeof(dep<Wrap>(0)) == 1);

// A template argument or a conversion type behind the qualifier fails.
template <class T> auto targ(int) -> decltype(dv<T>()->N::template g<typename T::nope>(), 0);
template <class T> char targ(...);
static_assert(sizeof(targ<Wrap>(0)) == 1);
template <class T> auto conv(int) -> decltype(dv<T>()->N::operator typename T::nope(), 0);
template <class T> char conv(...);
static_assert(sizeof(conv<Wrap>(0)) == 1);

// The same in a constraint and in a requirement whose instantiation succeeds.
template <class T> requires (sizeof(dv<T>()->N::B::size) > 0) int con(int);
template <class T> char con(...);
static_assert(sizeof(con<Wrap>(0)) == 1);
template <class T> constexpr bool body() { return requires { dv<T>()->N::B::~B(); }; }
static_assert(!body<Wrap>());

// No row: without a qualifier the argument fails before the `->` is applied.
template <class T> auto plain(int) -> decltype(dv<T>()->template g<typename T::nope>(), 0);
template <class T> char plain(...);
static_assert(sizeof(plain<Wrap>(0)) == 1);
// No row: a `.`.
template <class T> auto dot(int) -> decltype(dv<T &>().N::B::size, 0);
template <class T> char dot(...);
static_assert(sizeof(dot<None>(0)) == 1);
