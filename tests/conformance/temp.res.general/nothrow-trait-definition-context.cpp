struct Later;
// The trait is needed where the template is defined, and the specialization
// that would change its answer is declared later.
template <class U> struct Tr { static constexpr bool v = false; };
template <class U> struct P { P() noexcept(Tr<U>::v) {} };
struct Z { P<int> p; };
template <class T> int f() { return __is_nothrow_constructible(Z) ? 1 : 2; }
template <> struct Tr<int> { static constexpr bool v = true; };

// An argument of a partial specialization cannot depend on its parameters
// ([temp.spec.partial.general]/9), and one that waits for the
// instantiation does.
template <class U> struct R { R() noexcept(sizeof(U) == 4) {} };
struct Y { R<Later> r; };
template <class T, bool B> struct S {};
template <class T> struct S<T, __is_nothrow_constructible(Y)> {};
struct Later { int i; };
