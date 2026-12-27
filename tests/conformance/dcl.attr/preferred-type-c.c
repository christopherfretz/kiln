// clang extension preferred_type in C (C23 6.7.13.2, a vendor attribute):
// its argument is a type-name (6.7.8), so an enumeration needs its tag's
// keyword (6.7.3.4) and an undeclared name is an error.
//@ expect: compile-fail
//@ std: c23
//@ diag: 16:33 error "must use 'enum' tag to refer to type 'K'"
//@ diag: 17:27 error "unknown type name 'Missing'"
enum K { a, b };
typedef enum K Alias;
struct S {
  __attribute__((preferred_type(enum K))) unsigned a : 1;
  __attribute__((preferred_type(_Bool))) unsigned b : 1;
  [[clang::preferred_type(Alias)]] unsigned c : 1;
};
struct Bad {
  __attribute__((preferred_type(K))) unsigned a : 1;
  [[clang::preferred_type(Missing)]] unsigned b : 1;
};
