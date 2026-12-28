// Two overloads can differ only in a part of the signature that a key's
// header prints as `...` (the operand of `^^`) or by a closure's number. An
// attempt that fails on such an operand or closure commits no key there: both
// would have one header. The name keeps its `discarded-no-key` line
// (WP-5613, spec/ast.md 18.14.3).
// [temp.over.link]/5, [temp.deduct.general]/8.
//@ std: c++26
//@ args: -freflection -fkiln-written-ref-keys
//@ written-refs: unrowed-name-shared-header.refs
//@ skip(clang): clang does not implement P2996 reflection

template <class T> T dv();
struct S { int size; };

template <class T> constexpr int parm(decltype((void)^^T::na) *) { return 1; }
template <class T> constexpr int parm(decltype((void)^^T::nb) *) { return 2; }
template <class T> constexpr int parm(...) { return 0; }
static_assert(parm<S>(0) == 0);

template <class T> constexpr auto ret(T) -> decltype((void)[:^^T::na:], 1) { return 1; }
template <class T> constexpr auto ret(T) -> decltype((void)[:^^T::nb:], 1) { return 2; }
constexpr int ret(...) { return 0; }
static_assert(ret(S{}) == 0);

template <class T> constexpr int req(int (*)[requires { ^^T::na; } ? 1 : -1]) { return 1; }
template <class T> constexpr int req(int (*)[requires { ^^T::nb; } ? 1 : -1]) { return 2; }
template <class T> constexpr int req(...) { return 0; }
static_assert(req<S>(0) == 0);

template <class T> constexpr int conv(decltype((void)^^T::operator int) *) { return 1; }
template <class T> constexpr int conv(decltype((void)^^T::operator char) *) { return 2; }
template <class T> constexpr int conv(...) { return 0; }
static_assert(conv<S>(0) == 0);

template <class T, decltype((void)^^T::template na<int>, 0) = 0> constexpr int tmpl(T) { return 1; }
template <class T, decltype((void)^^T::template na<char>, 0) = 0> constexpr int tmpl(T) { return 2; }
constexpr int tmpl(...) { return 0; }
static_assert(tmpl(S{}) == 0);

// The difference is another expression without a printed form.
template <class T> constexpr auto lit(T, int (*)[sizeof((T){1})] = 0) -> decltype((void)^^T::na, 1) { return 1; }
template <class T> constexpr auto lit(T, int (*)[sizeof((T){2})] = 0) -> decltype((void)^^T::na, 1) { return 2; }
constexpr int lit(...) { return 0; }
static_assert(lit(S{}) == 0);

// The closures are the first of their signatures.
template <class T> constexpr auto lam(T t) -> decltype([]<class U>(U) -> decltype((void)^^U::na) {}(t), 1) { return 1; }
template <class T> constexpr auto lam(T t) -> decltype([]<class U>(U) -> decltype((void)^^U::nb) {}(t), 1) { return 2; }
constexpr int lam(...) { return 0; }
static_assert(lam(S{}) == 0);

// The attempt ends before the lambda, which is the only difference.
template <class T> constexpr int after(decltype((void)^^T::na, [] {}, 0)) { return 1; }
template <class T> constexpr int after(decltype((void)^^T::na, [] { return; }, 0)) { return 2; }
template <class T> constexpr int after(...) { return 0; }
static_assert(after<S>(0) == 0);

// The two calls have a closure each, as an argument the first attempt's
// closure does not stand for.
template <auto V> struct Av {};
template <class X> auto arg(X) -> decltype((void)^^X::na);
template <class T> auto calls(T t) -> decltype(arg(Av<[] { return 0; }>{}));
constexpr int calls(...) { return 0; }
static_assert(calls(S{}) == 0);
static_assert(calls(S{}) == 0);

// A partial specialization's arguments name such a function's local class.
template <class T, class = void> struct part { static constexpr int v = 0; };
template <class T> struct part<T, decltype((void)^^T::na)> { static constexpr int v = 1; };
template <class T> auto local(T, decltype((void)[](T) { return 0; }(dv<T>())) * = 0) { struct L {}; return L{}; }
static_assert(part<decltype(local(S{}))>::v == 0);

// A key whose answer depends on an attempt without a key counts a miss for it.
template <class T> using alias = decltype(ret(dv<T>()));
template <class T> concept sat = part<T>::v == 0 && sizeof(ret(dv<T>())) == sizeof(int);
template <class T, class U = decltype(ret(dv<T>()))> struct arg_default { static constexpr int v = 0; };
template <class T, class = void> struct partial { static constexpr int v = 0; };
template <class T> struct partial<T, decltype((void)ret(dv<T>()), dv<T>().nope)> { static constexpr int v = 1; };
template <class T> constexpr auto deduce(T t) -> decltype(ret(t), t.nope) { return 1; }
constexpr int deduce(...) { return 0; }
alias<S> alias_s;
static_assert(sat<S> && arg_default<S>::v == 0 && partial<S>::v == 0 && deduce(S{}) == 0);

// `...` is a part of these signatures: the keys are committed, each with a
// miss.
template <class T, class... Ts>
constexpr auto pack(T *, Ts *..., ...) -> decltype(sizeof(int[requires { dv<T *>()->T::na::~na(); } ? 1 : -1]) + (0 + ... + sizeof(Ts))) { return 1; }
template <class T>
constexpr auto pack(T *, ...) -> decltype(sizeof(int[requires { dv<T *>()->T::nb::~nb(); } ? 1 : -1])) { return 2; }
constexpr int pack(...) { return 0; }
static_assert(pack((S *)nullptr) == 0);
