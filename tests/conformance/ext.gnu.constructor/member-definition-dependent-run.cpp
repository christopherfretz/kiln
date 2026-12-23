// A value-dependent `constructor(N)` written only on a member function's
// definition is evaluated for each class specialization (clang 22; clang 19
// rejects a dependent priority; WP-4505).
//@ requires: clang>=22
//@ expect: run
//@ stdout: n200 n300 main
extern "C" int printf(const char*, ...);
template <int N> struct K { static void f(); };
template <int N> __attribute__((constructor(N))) void K<N>::f() { printf("n%d ", N); }
template struct K<300>;
template struct K<200>;
int main() { printf("main\n"); }
