//@ written-refs: subst-member-pointer-qualifiers.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20

template <class...> using void_t = void;
struct B { using X = int; };
struct S : B { struct X { int m; }; };

template <class T> concept HasMP = requires { sizeof(int T::X::*); };
constexpr bool required = HasMP<S>;
template <class T> concept SizeMP = sizeof(int T::X::*) > 0;
constexpr bool sized = SizeMP<S>;

template <class T, class = void> constexpr bool has = false;
template <class T>
constexpr bool has<T, decltype(void(sizeof(int T::X::*)))> = true;
constexpr bool partial = has<S>;

template <class T, class D = void_t<int T::X::*>> struct R { using d = D; };
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, typename R<T>::d> { static constexpr int v = 1; };
constexpr int delegated = P<S>::v;

template <class T, class D = decltype(sizeof(int T::X::*))> struct Standalone {};
Standalone<S> independent;

template <class T> using AliasMP = int T::X::*;
AliasMP<S> pointer = nullptr;

template <class T> int T::X::* select(int);
template <class T> void *select(...);
static_assert(__is_same(decltype(select<S>(0)), int S::X::*));
static_assert(required && sized && partial && delegated == 1);
