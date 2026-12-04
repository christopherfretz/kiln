// The address of a weak import under `extern template` is not a
// constant: a static member function defined in its class (not
// instantiated when the unit uses it) and a variable template
// specialization. A `constexpr` member, a `constexpr` function template
// and one with a deduced return type are instantiated when referenced, so
// they are defined, not weak, and their address is a constant. The note
// names a specialization without its template arguments, as clang
// prints the value. As in clang 22 and 19. WP-4306.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android31
//@ strict-diags
//@ diag: 27:16 error "constexpr variable 'b1' must be initialized by a constant expression"
//@ diag: 27:33 note "comparison against address of weak declaration '&sm' can only be performed at runtime"
//@ diag: 28:16 error "constexpr variable 'b2' must be initialized by a constant expression"
//@ diag: 28:30 note "comparison against address of weak declaration '&vd' can only be performed at runtime"
#define A __attribute__((availability(android, introduced=33)))
template <class T> struct E { static void sm() A {} constexpr static int cm() A { return 1; } };
extern template struct E<int>;
template <class T> constexpr int cfd() A;
template <class T> constexpr int cfd() { return 7; }
extern template int cfd<int>();
template <class T> auto afd() A;
template <class T> auto afd() { return 8; }
extern template auto afd<int>();
template <class T> T vd A;
extern template int vd<int>;
constexpr bool b1 = &E<int>::sm != nullptr;
constexpr bool b2 = &vd<int> != nullptr;
static_assert(&E<int>::cm != nullptr);
static_assert(&cfd<int> != nullptr);
static_assert(&afd<int> != nullptr);
