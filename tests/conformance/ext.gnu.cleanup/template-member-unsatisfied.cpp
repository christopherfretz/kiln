// [expr.prim.id.general]/4, [temp.inst]/3: a `cleanup` argument in a
// template naming a non-template static member with a trailing
// requires-clause, of the current instantiation or of a local class, names
// the instantiation's member. When the instantiation does not satisfy the
// requires-clause, naming it is ill-formed. The satisfied twin is
// template-member-constrained-run.cpp.
//@ expect: compile-fail
//@ oracle: gcc
//@ skip(clang): clang 19 and 22 keep the template definition's function
//@ strict-diags
//@ diag: 22:34 error "invalid reference to function 'f': constraints not satisfied"
//@ diag: 29:24 note "in instantiation of member function 'C<char>::g' requested here"
//@ diag: 21:33 note "because 'sizeof(char) > 1' (1 > 1) evaluated to false"
//@ diag: 25:36 error "invalid reference to function 'f': constraints not satisfied"
//@ diag: 24:36 note "in instantiation of member function 'h()::L::m' requested here"
//@ diag: 29:36 note "in instantiation of function template specialization 'h<char>' requested here"
//@ diag: 24:70 note "because 'sizeof(char) > 1' (1 > 1) evaluated to false"
extern "C" int printf(const char*, ...);
template<class T> struct C {
  // The definition's `f` is constrained on the enclosing template.
  static void f(int*) requires (sizeof(T) > 1) { printf("f\n"); }
  int g() { int v [[gnu::cleanup(f)]] = 0; return v; }
};
template<class T> int h() { struct L { static void f(int*) requires (sizeof(T) > 1) {}
    int m() { int v [[gnu::cleanup(f)]] = 0; return v; } };
  // A local class's member, named from the local class.
  return L().m();
}
int main() { C<char>().g(); return h<char>(); }
