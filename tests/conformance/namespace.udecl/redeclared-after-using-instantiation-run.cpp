// [namespace.udecl]/9 note 4, [over.match.viable]/2.3, [temp.dep.expr]:
// a default argument that a redeclaration of a base's member adds, seen
// through an older using-declaration from a template: by a call that does
// not depend on the template's parameters when it precedes the template, by
// a dependent one also when it precedes the instantiation only. So too
// where the using-declaration itself is dependent (`using T::m;`) and its
// class was instantiated before the redeclaration. GCC 13, 14 and 16.1
// agree; clang 22 and 19 call the other overload. What a non-dependent call
// does not see: redeclared-after-using-definition-run.cpp (WP-5941).
//@ expect: run
//@ skip(clang): clang does not see what a redeclaration adds after the using-declaration
//@ stdout: ok
extern "C" int printf(const char *, ...);
int failed;
void check(int line, int got, int want) {
  if (got != want)
    printf("line %d: got %d, want %d\n", line, got, want), ++failed;
}
#define CHECK(got, want) check(__LINE__, got, want)

// The redeclaration precedes the templates.
struct A {
  int m(int, int);
  int m(long);
  int operator()(int, int);
  int operator()(long);
};
struct DA : A {
  using A::m;
  using A::operator();
};
int A::m(int, int b = 5) { return b; }
int A::m(long) { return 2; }
int A::operator()(int, int b = 5) { return b; }
int A::operator()(long) { return 2; }
template <class T> int before_object(T) {
  DA d;
  return d.m(0);
}
template <class T> int before_call(T) {
  DA d;
  return d(0) * 10 + d.operator()(0);
}
template <class T> struct XA : DA {
  int unqualified() { return m(0); }
  int through_this() { return this->m(0); }
};

// It follows them, and the call is dependent.
struct B {
  int m(int, int);
  int m(long);
  int operator()(int, int);
  int operator()(long);
};
struct DB : B {
  using B::m;
  using B::operator();
};
template <class T> int after_argument(T t) {
  DB d;
  return d.m(t);
}
template <class T> int after_object() {
  T d;
  return d.m(0);
}
template <class T> int after_call(T t) {
  DB d;
  return d(t);
}
template <class T> struct XB : DB {
  int through_this(T t) { return this->m(t); }
  template <int... I> int pack() { return this->m(I...); }
};
template <class T> struct Base : T {
  int through_this() { return this->m(0); }
  int named_base() { return this->T::m(0); }
};
// The call depends on a member it may name, not on its argument.
template <class T> struct OwnBeside : DB {
  using DB::m;
  int m(T *, T *, T *);
  int through_this() { return this->m(0); }
};
struct C {
  int operator()(char *) { return 7; }
  int m(char *, char *) { return 7; }
};
template <class T> struct UsingBeside : DB, T {
  using DB::m;
  using T::m;
  int through_this() { return this->m(0); }
};

// A dependent using-declaration, its class instantiated before.
template <class T> struct U : T {
  using T::m;
  int unqualified() { return m(0); }
  int through_this() { return this->m(0); }
  int named_class() { return U::m(0); }
};
U<B> u;
template <class... T> struct Overloaded : T... {
  using T::operator()...;
  using T::m...;
  int call() { return this->operator()(0); }
  int member() { return m(0); }
};
Overloaded<B, C> o;

int B::m(int, int b = 5) { return b; }
int B::m(long) { return 2; }
int B::operator()(int, int b = 5) { return b; }
int B::operator()(long) { return 2; }

int main() {
  CHECK(before_object(0), 5);
  CHECK(before_call(0), 55);
  CHECK(XA<int>().unqualified(), 5);
  CHECK(XA<int>().through_this(), 5);
  CHECK(after_argument(0), 5);
  CHECK(after_object<DB>(), 5);
  CHECK(after_call(0), 5);
  CHECK(XB<int>().through_this(0), 5);
  CHECK(XB<int>().pack<0>(), 5);
  CHECK(Base<DB>().through_this(), 5);
  CHECK(Base<DB>().named_base(), 5);
  CHECK(OwnBeside<int>().through_this(), 5);
  CHECK(UsingBeside<C>().through_this(), 5);
  CHECK(u.unqualified(), 5);
  CHECK(u.through_this(), 5);
  CHECK(u.named_class(), 5);
  CHECK(u.m(0), 5);
  CHECK(o.call(), 5);
  CHECK(o.member(), 5);
  CHECK(o(0), 5);
  CHECK(o.m(0), 5);
  if (!failed)
    printf("ok\n");
  return failed != 0;
}
