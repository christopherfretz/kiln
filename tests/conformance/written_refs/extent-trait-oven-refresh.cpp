// The first constant evaluated after a class completes rebuilds what the
// evaluator stored for the class while it was incomplete (a pointer to it, a
// pointer to its member). That is no read of the class by the evaluated
// constant (WP-6241, spec/ast.md §18.14.11): a trait that happens to be this
// first evaluation is not charged for it, and its keys do not depend on
// whether an unrelated constant came before. The namespaces `first*` and
// `later*` differ in that constant only. What a trait does read stays in its
// read set in both orders (`read_first`, `read_later`).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-trait-oven-refresh.refs

// The trait reads `M<int>` and the constant 0, not `Pair<int>`.
namespace first {
template <class T> struct Pair { T a; long b; };
template <class T> struct M { Pair<T> *p; M(unsigned n = 0); };
template <class T> constexpr bool ctor_v = __is_constructible(T);
constexpr Pair<int> *null = nullptr;
static_assert(null == nullptr);
Pair<int> x;
template <class T, bool = ctor_v<M<T>>> void f(T);
void g() { f(1); }
} // namespace first
namespace later {
template <class T> struct Pair { T a; long b; };
template <class T> struct M { Pair<T> *p; M(unsigned n = 0); };
template <class T> constexpr bool ctor_v = __is_constructible(T);
constexpr Pair<int> *null = nullptr;
static_assert(null == nullptr);
Pair<int> x;
static_assert(1 + 1 == 2);
template <class T, bool = ctor_v<M<T>>> void f(T);
void g() { f(1); }
} // namespace later

// A pointer to a member of a class that was being defined.
namespace first_member {
template <class T> struct N { T m; static constexpr int N::*p = &N::m; static_assert(p != nullptr); };
template <class T> struct M { N<T> *p; M(unsigned n = 0); };
template <class T> constexpr bool ctor_v = __is_constructible(T);
N<int> x;
template <class T, bool = ctor_v<M<T>>> void f(T);
void g() { f(1); }
} // namespace first_member
namespace later_member {
template <class T> struct N { T m; static constexpr int N::*p = &N::m; static_assert(p != nullptr); };
template <class T> struct M { N<T> *p; M(unsigned n = 0); };
template <class T> constexpr bool ctor_v = __is_constructible(T);
N<int> x;
static_assert(1 + 1 == 2);
template <class T, bool = ctor_v<M<T>>> void f(T);
void g() { f(1); }
} // namespace later_member

// The default argument reads `Pair<int>`: `cert=0` in both orders.
int pick(...) noexcept(false);
int pick(char (*)[8]) noexcept;
template <bool B> struct Bool {};
namespace read_first {
template <class T> struct Q { int v = 8; };
template <class T> struct Pair : Q<T> {};
template <class T> struct M { Pair<T> *p; M(int n = pick((char (*)[Pair<T>().v])nullptr)) noexcept; };
template <class T> struct S : Bool<__is_nothrow_constructible(T)> {};
constexpr Pair<int> *null = nullptr;
static_assert(null == nullptr);
Pair<int> x;
S<M<int>> s;
} // namespace read_first
namespace read_later {
template <class T> struct Q { int v = 8; };
template <class T> struct Pair : Q<T> {};
template <class T> struct M { Pair<T> *p; M(int n = pick((char (*)[Pair<T>().v])nullptr)) noexcept; };
template <class T> struct S : Bool<__is_nothrow_constructible(T)> {};
constexpr Pair<int> *null = nullptr;
static_assert(null == nullptr);
Pair<int> x;
static_assert(1 + 1 == 2);
S<M<int>> s;
} // namespace read_later
