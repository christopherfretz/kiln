// [basic.link]/6, [dcl.meaning.general]/3.5: a block-scope declaration
// belongs to its innermost enclosing namespace. Inline namespace members
// do not participate in redeclaration lookup from the enclosing namespace.
//@ expect: run
namespace N {
int outer_only(int) { return 1; }
int outer_value = 2;

inline namespace I {
int f(int) { return 3; }
int a = 4;

inline namespace J {
int g(int) { return 5; }
int b = 6;
}

int from_inner() {
  long g(int);
  extern long b;
  long outer_only(int);
  extern long outer_value;
  return int(g(0) + b + outer_only(0) + outer_value);
}
long g(int) { return 15; }
long b = 16;
long outer_only(int) { return 17; }
long outer_value = 18;

int same_namespace() {
  int f(int);
  extern int a;
  return f(0) + a;
}
}

int from_outer() {
  long f(int);
  extern long a;
  return int(f(0) + a);
}
long f(int) { return 11; }
long a = 12;
}

int main() {
  return N::from_outer() == 23 && N::from_inner() == 66 && N::same_namespace() == 7 ? 0 : 1;
}
