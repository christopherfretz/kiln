// [basic.lval], [class.abstract]/3: a call of a function that returns an
// abstract class is ill-formed, so `__is_invocable` and
// `__is_nothrow_invocable` are false for it, as in g++ 16.1, the only other
// compiler that has them. kiln answered true (WP-5869).
// Elsewhere kiln accepts the call, as clang does (WP-6046): the library's
// `std::is_invocable` and `std::is_nothrow_invocable`, which kiln does not
// implement with these traits, stay true.
//@ std: c++20
//@ expect: compile-ok
//@ oracle: gcc
//@ skip(clang): clang 19/22 have no __is_invocable
//@ strict-diags
namespace is_invocable {
#define TRAIT(Z, W) __is_invocable(Z (*)())
#define MEMBER X x;
#include "../ext.traits/Inputs/nothrow-trait-abstract-class.h"
}
namespace is_invocable_trivial_destructor {
#define TRAIT(Z, W) __is_invocable(Z (*)())
#define MEMBER
#include "../ext.traits/Inputs/nothrow-trait-abstract-class.h"
}
namespace is_nothrow_invocable {
#define TRAIT(Z, W) __is_nothrow_invocable(Z (*)() noexcept)
#define MEMBER X x;
#include "../ext.traits/Inputs/nothrow-trait-abstract-class.h"
}
namespace is_nothrow_invocable_trivial_destructor {
#define TRAIT(Z, W) __is_nothrow_invocable(Z (*)() noexcept)
#define MEMBER
#include "../ext.traits/Inputs/nothrow-trait-abstract-class.h"
}

struct Destroyed { ~Destroyed(); };
struct Trivial { virtual void f() = 0; };
struct NonTrivial { Destroyed d; virtual void f() = 0; };
struct FromBase : Destroyed { virtual void f() = 0; };
struct PureDestructor { virtual ~PureDestructor() = 0; };
struct Inherited : Trivial {};
struct Concrete : Trivial { void f(); };
template <class T> struct Specialization { virtual void f() = 0; };

template <class F, class... A> constexpr bool invocable = __is_invocable(F, A...);
template <class F, class... A> constexpr bool nothrow = __is_nothrow_invocable(F, A...);
template <class F, class... A>
constexpr bool neither = !invocable<F, A...> && !nothrow<F, A...>;
template <class F, class... A>
constexpr bool both = invocable<F, A...> && nothrow<F, A...>;

// The whole type depends.
static_assert(neither<Trivial (*)() noexcept>);
static_assert(neither<NonTrivial (*)() noexcept>);
static_assert(neither<FromBase (*)() noexcept>);
static_assert(neither<PureDestructor (*)() noexcept>);
static_assert(neither<Inherited (*)() noexcept>);
static_assert(neither<Specialization<int> (*)() noexcept>);
static_assert(neither<const Trivial (*)() noexcept>);
static_assert(neither<Trivial (&)() noexcept>);

// Every form of INVOKE that calls a function.
struct Members {
  Trivial member() noexcept;
  Trivial &reference() noexcept;
  int data;
};
struct Object { Trivial operator()(int) const noexcept; };
struct Surrogate {
  using Function = Trivial (*)(int) noexcept;
  operator Function() const noexcept;
};
struct Generic { template <class T> T operator()(T *) const noexcept; };
static_assert(neither<Trivial (Members::*)() noexcept, Members &>);
static_assert(neither<Trivial (Members::*)() noexcept, Members *>);
static_assert(neither<Object, int>);
static_assert(neither<Surrogate, int>);
static_assert(neither<Generic, Trivial *>);

// No object of an abstract class is made.
static_assert(both<Trivial &(*)() noexcept>);
static_assert(both<Trivial &&(*)() noexcept>);
static_assert(both<Trivial *(*)() noexcept>);
static_assert(both<Concrete (*)() noexcept>);
static_assert(both<void (*)(const Trivial &) noexcept, Trivial &>);
static_assert(both<Trivial &(Members::*)() noexcept, Members &>);
static_assert(both<int Members::*, Members &>);
static_assert(both<Generic, Concrete *>);
static_assert(both<void (*)() noexcept>);

// The call itself is accepted, as in clang.
#ifdef __KILN_MAJOR__
Trivial make() noexcept;
static_assert(noexcept(make()));
#endif
