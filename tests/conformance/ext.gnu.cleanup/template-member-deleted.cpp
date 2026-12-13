// [dcl.fct.def.delete]/2, [temp.inst]/3: a `cleanup` argument in a class
// template naming a static member of the current instantiation names the
// instantiation's member, which is deleted for `C<int>` by an explicit
// specialization: the instantiation is a use of a deleted function.
//@ expect: compile-fail
//@ oracle: gcc
//@ skip(clang): clang 19 and 22 keep the template definition's function and accept
//@ strict-diags
//@ diag: 15:34 error "attempt to use a deleted function"
//@ diag: 18:30 note "in instantiation of member function 'C<int>::g' requested here"
//@ diag: 17:25 note "'f' has been explicitly marked deleted here"
template<class T> struct C {
  static void f(int*) {}
  // The definition's `f` is not deleted.
  int g() { int v [[gnu::cleanup(f)]] = 0; return v; }
};
template<> void C<int>::f(int*) = delete;
int main() { return C<int>().g(); }
