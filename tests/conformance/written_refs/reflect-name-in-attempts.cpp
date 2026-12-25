// A name in a reflect-expression's operand that resolved has no entry. The
// key of the attempt that reads it counts one miss: when the attempt fails
// later, for another reason or on an ordinary name, when it is a deduction
// whose caller has the key, and in a fold over a pack (WP-5613, spec/ast.md
// 18.9.4, 18.14.3).
// [expr.reflect], [temp.deduct.general]/8, [temp.spec.partial.match]/2.
//@ std: c++26
//@ args: -freflection -fkiln-written-ref-keys
//@ written-refs: reflect-name-in-attempts.refs
//@ skip(clang): clang does not implement P2996 reflection

struct S {
  int size;
};

// The destructor name that fails has no entry either.
template <class X> X val();
template <class X> using Destroy = decltype(sizeof(int[requires { val<X *>()->X::na::~na(); } ? 1 : -1]));

// `int` does not match `void`.
template <class T, class = void> struct Mismatch { static constexpr int v = 0; };
template <class T> struct Mismatch<T, decltype((void)^^T::size, 0)> { static constexpr int v = 1; };
static_assert(Mismatch<S>::v == 0);

// `nope` fails, and is counted beside `size`.
template <class T, class = void> struct Partial { static constexpr int v = 0; };
template <class T> struct Partial<T, decltype((void)^^T::size, (void)T::nope)> { static constexpr int v = 1; };
static_assert(Partial<S>::v == 0);
template <class T> auto deduced(T) -> decltype((void)^^T::size, T::nope);
constexpr int deduced(...) { return 0; }
static_assert(deduced(S{}) == 0);

// The deduction succeeds and has no key: the alias counts the miss.
template <class T> constexpr int callee(decltype((void)^^T::size) *) { return 1; }
template <class T> using Caller = decltype(callee<T>(nullptr));
Caller<S> caller = 0;

template <class... T> using Fold = decltype(((void)^^T::size, ...), 0);
Fold<S, S> fold = 0;

// The attempt has other misses: `size` adds none and replaces none.
template <class T, class = void> struct Two { static constexpr int v = 0; };
template <class T> struct Two<T, decltype((void)^^T::size, (void)val<Destroy<T>>())> { static constexpr int v = 1; };
static_assert(Two<S>::v == 0);
