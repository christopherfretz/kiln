// [temp.names]/9, [over.over]/5: a `cleanup` argument in a class template
// naming a specialization of a constrained member function template of
// the current instantiation names no function for `C<char>`, whose
// constraints are not satisfied: as for a template-id at the definition,
// the argument is not a single function. The satisfied twin is a row of
// template-member-template-run.cpp. GCC accepts no template-id as a
// `cleanup` argument.
//@ expect: compile-fail
//@ args: -Wno-gcc-compat
//@ skip(clang): clang 19 and 22 keep the template definition's function and accept
//@ strict-diags
//@ diag: 18:34 error "'cleanup' argument 'sf' is not a single function"
//@ diag: 20:24 note "in instantiation of member function 'C<char>::g' requested here"
//@ diag: 17:58 note "candidate function template"
extern "C" int printf(const char*, ...);
template<class T> struct C {
  template<class U> requires (sizeof(T) > 1) static void sf(int*) { printf("sf\n"); }
  int g() { int v [[gnu::cleanup(sf<char>)]] = 0; return v; }
};
int main() { C<char>().g(); }
