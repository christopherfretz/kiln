// [dcl.fct.def.delete]/2, [temp.inst]/3: a `cleanup` argument in a class
// template naming a specialization of a member function template of the
// current instantiation names the instantiation's specialization, which
// for `C<int>` is a deleted explicit specialization: the instantiation is a
// use of a deleted function. GCC accepts no template-id as a `cleanup`
// argument.
//@ expect: compile-fail
//@ args: -Wno-gcc-compat
//@ skip(clang): clang 19 and 22 keep the template definition's function and accept
//@ strict-diags
//@ diag: 16:34 error "attempt to use a deleted function"
//@ diag: 19:30 note "in instantiation of member function 'C<int>::g' requested here"
//@ diag: 18:36 note "'sf<char>' has been explicitly marked deleted here"
template<class T> struct C {
  template<class U> static void sf(int*) {}
  int g() { int v [[gnu::cleanup(sf<char>)]] = 0; return v; }
};
template<> template<> void C<int>::sf<char>(int*) = delete;
int main() { return C<int>().g(); }
