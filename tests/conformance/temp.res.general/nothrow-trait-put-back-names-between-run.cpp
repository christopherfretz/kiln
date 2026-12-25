// nothrow-trait-put-back-names-run.cpp for an initializer that is put back
// between others that stay: only the numbers of its own closure types are
// given again, and two closures share no number. The names are clang's for
// the same program without the trait (WP-5832).
//@ std: c++20
//@ expect: run
//@ args: %{test_dir}/Inputs/nothrow-trait-put-back-names-between-other.cpp
//@ stdout: 1 2 3 4 5
//@ skip(clang): clang diagnoses the error at the template's definition
//@ skip(gcc): g++ names the data member in the closure's mangled name
template <class L> int use(L, int i) { static int id; return id = i; }

struct Later;
template <class U> struct Between {
  int a = use([] {}, 1);
  int b = use([] { return int(sizeof(U)); }, 2);
  int c = use([] {}, 3);
};
template <class U> struct Type {
  int a = use([] { return 1; }, 4) + (sizeof(U) ? 0 : 0);
  decltype([] { return 3; }) q;
  int b = use([] { return 2; }, 5);
};
#ifndef NO_TRAIT
template <class T> int f() {
  return __is_nothrow_constructible(Between<Later>) + __is_nothrow_constructible(Type<Later>);
}
#endif
struct Later { int i; };
void print();
int main() {
  Between<Later> b;
  Type<Later> t;
  print();
}
