// WP-4509: a default can perform a lookup even when an earlier argument
// failed. The key that maps the concept-id must account for the default.
//@ expect: compile-ok
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-partial-satisfaction-defaults.refs

struct Base {};
long g(...);
long f(...);
template<class T> T mk();
namespace n1 {
struct A : Base {};
int g(Base);
int f(Base);
}

template<class T, class U, class V = decltype(g(mk<T>()))>
concept TypeDefault = sizeof(V) == sizeof(int) || sizeof(U) == 0;
template<class T, class U, int N = sizeof(f(mk<T>()))>
concept ValueDefault = N == sizeof(int) || sizeof(U) == 0;

template<class T> concept TypeCaller = TypeDefault<T, typename T::missing>;
template<class T> concept ValueCaller = ValueDefault<T, typename T::missing>;
template<class T, class U> concept Nested = TypeDefault<T, U>;
template<class T> concept NestedCaller = Nested<T, typename T::missing>;

static_assert(TypeCaller<n1::A>);
static_assert(ValueCaller<n1::A>);
static_assert(NestedCaller<n1::A>);
