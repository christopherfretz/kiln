// [expr.prim.req.general]/4-5, [expr.prim.lambda.general]/4: a parameter of a
// requires-expression is in scope in the requires-clause of a lambda written
// in its body, and the clause is checked when the lambda is called there.
// (clang 19 crashes on it.)
//@ std: c++20
//@ requires: clang>=22
struct S { static constexpr bool v = true; using t = int; };
struct N { static constexpr bool v = false; using t = char; };

template <class T> concept Trailing = requires(T t) {
  [](T *) requires (decltype(t)::v) { return 1; }((T *)nullptr);
};
static_assert(Trailing<S>);
static_assert(!Trailing<N>);

template <class T> constexpr bool var = requires(T t) {
  [](T *) requires (decltype(t)::v) { return 1; }((T *)nullptr);
};
static_assert(var<S>);
static_assert(!var<N>);

// Generic lambdas, with a trailing clause and one in the template head.
template <class T> concept Generic = requires(T t) {
  [](auto) requires (decltype(t)::v) { return 1; }(0);
};
static_assert(Generic<S>);
static_assert(!Generic<N>);
template <class T> concept Head = requires(T t) {
  []<class U> requires (U::v && decltype(t)::v) (U) { return 1; }(S{});
};
static_assert(Head<S>);
static_assert(!Head<N>);

// The clause is a requires-expression of its own, and has a nested requirement.
template <class T> concept Expr = requires(T t) {
  [](T *) requires requires { t; typename decltype(t)::t; } { return 1; }((T *)nullptr);
};
static_assert(Expr<S>);
static_assert(!Expr<int>);
template <class T> concept Nested = requires(T t) {
  [](T *) requires requires(int i) { i; requires decltype(t)::v; } { return 1; }((T *)nullptr);
};
static_assert(Nested<S>);
static_assert(!Nested<N>);

// A parameter whose type names another parameter.
template <class T> concept Chain = requires(T t, typename decltype(t)::t u) {
  [](int) requires (sizeof(u) == sizeof(int)) {}(0);
};
static_assert(Chain<S>);
static_assert(!Chain<N>);

// A lambda in a lambda.
template <class T> concept Deep = requires(T t) {
  [] { return [](int) requires (decltype(t)::v) { return 1; }; }()(0);
};
static_assert(Deep<S>);
static_assert(!Deep<N>);
// Parameter packs.
template <class... T> concept Fold = requires(T... t) {
  [](int) requires (decltype(t)::v && ...) {}(0);
};
static_assert(Fold<>);
static_assert(Fold<S, S>);
static_assert(!Fold<S, N>);
template <class... T> concept Size = requires(T... t) {
  [](int) requires (sizeof...(t) == 2) {}(0);
};
static_assert(Size<S, N>);
static_assert(!Size<S>);

int main() {}
