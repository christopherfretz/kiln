// [temp.constr.normal], WP-4509: the failed slot leaves independent
// atoms of the mapped concept available for satisfaction.
//@ expect: compile-ok
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-partial-satisfaction.refs

struct Base {};
template<class T> T mk();
namespace n1 { struct A : Base {}; int f(Base); }
namespace n2 { struct B : Base {}; long f(Base); }

template<class T, class U>
concept CP2 = sizeof(f(mk<T>())) == sizeof(int) || sizeof(U) == 0;
template<class T, class U> concept Bridge = CP2<T, U>;
template<class T> concept Mapped = Bridge<T, typename T::missing>;

static_assert(Mapped<n1::A>);
static_assert(!Mapped<n2::B>);

template<class T> struct Select { static constexpr int value = 0; };
template<class T> requires CP2<T, typename T::missing>
struct Select<T> { static constexpr int value = 1; };
static_assert(Select<n1::A>::value == 1);
static_assert(Select<n2::B>::value == 0);
