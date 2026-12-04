// [class.mem.general]/7, [except.spec]/5 (WP-4234b):
// A qualified friend declaration naming a member of a class template
// specialization delays its parenthesized `noexcept(...)` to the complete-class
// context of the befriending class (so private and later-declared members are
// accessible there, and the member's uninstantiated exception specification is
// instantiated only once friendship has been granted). Non-befriended sibling
// members still fail access when their exception specifications are needed.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 22:96 error "'s' is a private member of 'Q'"
//@ diag: 27:31 note "in instantiation of exception specification for 'b' requested here"
//@ diag: 25:32 note "declared private here"
//@ diag: 30:99 error "'s' is a private member of 'Q2'"
//@ diag: 33:33 note "in instantiation of exception specification for 'b' requested here"
//@ diag: 31:33 note "declared private here"
//@ diag: 36:62 error "'s' is a private member of 'Q3'"
//@ diag: 40:33 note "in instantiation of exception specification for 'a' requested here"
//@ diag: 39:33 note "declared private here"

// Out-of-line definitions: only non-befriended `S<Q>::b` fails.
template <class T> struct S { void a() noexcept(noexcept(T::s)); void b() noexcept(noexcept(T::s)); };
template <class T> void S<T>::a() noexcept(noexcept(T::s)) {}
template <class T> void S<T>::b() noexcept(noexcept(T::s)) {}
struct Q { private: static int s; friend void S<Q>::a() noexcept(noexcept(Q::s)); };
static_assert(noexcept(S<Q>().a()));
static_assert(noexcept(S<Q>().b()));

// In-class definitions: only non-befriended `S2<Q2>::b` fails.
template <class T> struct S2 { void a() noexcept(noexcept(T::s)) {} void b() noexcept(noexcept(T::s)) {} };
struct Q2 { private: static int s; friend void S2<Q2>::a() noexcept(noexcept(Q2::s)); };
static_assert(noexcept(S2<Q2>().a()));
static_assert(noexcept(S2<Q2>().b()));

// Befriending `b` instead of `a`: only non-befriended `S3<Q3>::a` fails.
template <class T> struct S3 { void a() noexcept(noexcept(T::s)); void b() noexcept(noexcept(T::s)); };
template <class T> void S3<T>::a() noexcept(noexcept(T::s)) {}
template <class T> void S3<T>::b() noexcept(noexcept(T::s)) {}
struct Q3 { private: static int s; friend void S3<Q3>::b() noexcept(noexcept(Q3::s)); };
static_assert(noexcept(S3<Q3>().a()));
static_assert(noexcept(S3<Q3>().b()));

// Private member declared after the friend declaration (complete-class context).
template <class T> struct S4 { void a() noexcept(noexcept(T::s)) {} };
struct Q4 { friend void S4<Q4>::a() noexcept(noexcept(Q4::s)); private: static int s; };
static_assert(noexcept(S4<Q4>().a()));
