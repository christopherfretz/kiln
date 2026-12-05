// A default's ADL can change while the specialization's arguments stay the
// same ([temp.arg.general]/9). Keep each completed substitution's bindings.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-concrete-defaults.refs

struct Base0 {};
template<class T> T mk();
namespace n1 { struct A : Base0 {}; struct D : Base0 {}; int f(Base0); }
namespace n2 { struct C : Base0 {}; struct E : Base0 {}; int f(Base0); }

template<class U, class V = decltype(f(mk<U>()))> struct DD { using type = V; };
DD<n1::A> a;
DD<n1::D> d;
DD<n2::C> c;
DD<n1::A> repeat;
DD<n2::E, int> explicit_arg;

template<class U, class V = decltype(f(mk<U>()))> constexpr int Variable = sizeof(V);
static_assert(Variable<n2::C> == sizeof(int));
template<class U, class V = decltype(f(mk<U>()))> using Alias = V;
Alias<n1::A> alias;

template<class U, class V = U> struct Trivial {};
Trivial<int> trivial;
template<class U, class V = decltype(f(mk<U>()))> V function_default(U) { return {}; }
int function_use() { return function_default(n1::A{}); }

struct Constant { static constexpr int value = 2; };
struct NonConstant { static int value; };
template<class U, int N = U::value> struct Value {};
template<class...> using Void = void;
template<class U, class = void> constexpr bool HasValue = false;
template<class U> constexpr bool HasValue<U, Void<Value<U>>> = true;
static_assert(HasValue<Constant>);
static_assert(!HasValue<NonConstant>);
