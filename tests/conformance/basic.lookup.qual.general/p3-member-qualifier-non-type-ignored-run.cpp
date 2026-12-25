// [basic.lookup.qual.general]/1: lookup of a name before `::` considers only
// namespaces, types and templates whose specializations are types. A variable, a
// function, an enumerator, a concept or a member named `A` where the expression is does
// not hide the `A` of the object's class (WP-5817). clang 19 and 22 and g++ 13, 14 and
// 16.1 accept every line; kiln said "'A' is not a class, namespace, or enumeration".
//@ expect: run
//@ stdout: variable=0 function=0 function_template=0 enumerator=0 concept_name=0 using_variable=0 data_member=0 member_function=0 member_enumerator=0 local=0 parameter=0 template_parameter=0
extern "C" int printf(const char *, ...);
struct B2 { int m() { return 50; } };
struct X : B2 { using A = B2; };

#define FORMS                                                                  \
  template <class T> struct C : T {                                            \
    int f() { return this->A::m(); }                                           \
    int g(C *p) { return p->A::m(); }                                          \
  };                                                                           \
  template <class T> int h(T &t) { return t.A::m(); }                          \
  template <class T> int i(T *t) { return t->A::m(); }                         \
  int run() { C<X> c; return c.f() != 50 || c.g(&c) != 50 || h(c) != 50 || i(&c) != 50; }

namespace variable { int A; FORMS }
namespace function { void A(); FORMS }
namespace function_template { template <class U> void A(U); FORMS }
namespace enumerator { enum { A }; FORMS }
namespace concept_name { template <class U> concept A = true; FORMS }
namespace using_variable { namespace N { int A; } using N::A; FORMS }

namespace data_member {
template <class T> struct C : T { int A = 1; int f() { return this->A::m() + this->A; } };
int run() { return C<X>().f() != 51; }
}  // namespace data_member
namespace member_function {
template <class T> struct C : T { int A() { return 1; } int f() { return this->A::m() + this->A(); } };
int run() { return C<X>().f() != 51; }
}  // namespace member_function
namespace member_enumerator {
template <class T> struct C : T { enum { A = 1 }; int f() { return this->A::m() + A; } };
int run() { return C<X>().f() != 51; }
}  // namespace member_enumerator
namespace local {
template <class T> struct C : T { int f() { int A = 1; return this->A::m() + A; } };
template <class T> int g(T &t) { int A = 1; return t.A::m() + A; }
int run() { C<X> c; return c.f() != 51 || g(c) != 51; }
}  // namespace local
namespace parameter {
template <class T> struct C : T { int f(int A) { return this->A::m() + A; } };
int run() { return C<X>().f(1) != 51; }
}  // namespace parameter
namespace template_parameter {
template <int A, class T> struct C : T { int f() { return this->A::m() + A; } };
template <int A, class T> int g(T &t) { return t.A::m() + A; }
int run() { X x; return C<1, X>().f() != 51 || g<1>(x) != 51; }
}  // namespace template_parameter

int main() {
  const char *sep = "";
#define SHOW(c) printf("%s%s=%d", sep, #c, c::run()), sep = " "
  SHOW(variable);
  SHOW(function);
  SHOW(function_template);
  SHOW(enumerator);
  SHOW(concept_name);
  SHOW(using_variable);
  SHOW(data_member);
  SHOW(member_function);
  SHOW(member_enumerator);
  SHOW(local);
  SHOW(parameter);
  SHOW(template_parameter);
  printf("\n");
}
