// A name in a requirement that fails without an entry to give it (`~nope`),
// where the substitution around the requirement completes: an alias template,
// a default template argument and the type of a template parameter have a key
// then, which counts the miss (WP-5613, spec/ast.md 18.14.3).
// [expr.prim.req.general]/5, [temp.alias], [temp.param]/14, [class.dtor].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: completed-unrowed-name.refs

template <class T> T dv();
struct S {};

template <class T> using al = decltype(sizeof(int[!requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1]));
al<S> x;
al<S> y;

template <class T, class U = decltype(sizeof(int[!requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1]))>
struct def {};
def<S> d;

template <class T, decltype(sizeof(int[!requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1])) N>
struct par {};
par<S, 1> p;

// The same inside a partial specialization's argument and a signature.
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)al<T>())> { static constexpr int v = 1; };
static_assert(P<S>::v == 1);
template <class T> constexpr int f(T, al<T> = 0) { return 1; }
static_assert(f(S{}) == 1);
