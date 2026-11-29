// [temp.dep.candidate]/1, [stmt.ranged]: ordinary unqualified lookup for the
// synthesized `!=`, `++`, and `*` operators of a dependent range-based `for`
// runs at the template definition point (not at instantiation). Non-ADL
// operators declared before the template are found; non-ADL operators declared
// after the template are not found (WP-3706).
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ xfail(clang): clang 19 and 22 (and GCC 16) do not capture definition-context lookup for synthesized range-for operators and accept
//@ diag: 27:15 error "call to function 'operator!=' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 35:25 note "in instantiation of function template specialization 'loop<n::RLate>' requested here"
//@ diag: 30:6 note "'operator!=' should be declared prior to the call site or in namespace 'n'"
//@ diag: 27:17 note "in implicit call to 'operator!=' for iterator of type 'n::RLate'"
//@ diag: 19:33 note "selected 'begin' function with iterator type 'ItLate'"
namespace n {
struct ItOk { int *p; };
struct ROk { int a[2]; ItOk begin(); ItOk end(); };
struct ItLate { int *p; };
struct RLate { int a[2]; ItLate begin(); ItLate end(); };
}

bool operator!=(n::ItOk a, n::ItOk b) { return a.p != b.p; }
n::ItOk &operator++(n::ItOk &a) { ++a.p; return a; }
int operator*(n::ItOk a) { return *a.p; }

template <class T> void loop(T &r) {
  for (auto x : r) (void)x;
}

bool operator!=(n::ItLate a, n::ItLate b) { return a.p != b.p; }
n::ItLate &operator++(n::ItLate &a) { ++a.p; return a; }
int operator*(n::ItLate a) { return *a.p; }

void ok(n::ROk &r) { loop(r); }
void bad(n::RLate &r) { loop(r); }
