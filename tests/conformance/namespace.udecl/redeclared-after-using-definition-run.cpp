// [temp.nondep]/1, [temp.res.general]/2: a member call in a template with
// neither a dependent name nor a dependent argument calls what the definition
// saw: a default argument that a redeclaration of the base's member adds
// between the template and its instantiation is not used, also when the
// member is found through a using-declaration. (Such a program is
// ill-formed, no diagnostic required.) clang 22 and 19 and GCC 13, 14 and
// 16.1 give the same answers. Other calls:
// redeclared-after-using-instantiation-run.cpp (WP-5941).
//@ expect: run
//@ stdout: ok
extern "C" int printf(const char *, ...);
int failed;
void check(int line, int got, int want) {
  if (got != want)
    printf("line %d: got %d, want %d\n", line, got, want), ++failed;
}
#define CHECK(got, want) check(__LINE__, got, want)

struct B {
  int m(int, int);
  int m(long);
  int amb(int, int);
  int amb(int);
  int split(int, int, int = 7);
  int split(long);
  int operator()(int, int);
  int operator()(long);
  static int s(int, int);
  static int s(long);
  char size(long);
  int size(int, int);
  int beside(int, int);
};
struct D : B {
  using B::amb;
  using B::m;
  using B::split;
  using B::operator();
  using B::beside;
  using B::s;
  using B::size;
  int beside(long) { return 2; }
};

template <class T> int object(T) {
  D d;
  return d.m(0);
}
template <class T> int pointer(T) {
  D d, *p = &d;
  return p->m(0);
}
template <class T> int qualified(T) {
  D d;
  return d.D::m(0);
}
template <class T> int parens(T) {
  D d;
  return (d.m)(0);
}
template <class T> int ambiguous(T) {
  D d;
  return d.amb(0);
}
template <class T> int partly(T) {
  D d;
  return d.split(0);
}
template <class T> int call_operator(T) {
  D d;
  return d.operator()(0);
}
template <class T> int static_member(T) { return D::s(0); }
template <class T> int own_beside(T) {
  D d;
  return d.beside(0);
}
auto generic_lambda = [](auto) {
  D d;
  return d.m(0);
};
template <class T>
concept Small = requires(D d) { requires sizeof(d.size(0)) == 1; };

// In a class template with a non-dependent base the object's type is the
// template's own, the call still not dependent ([temp.dep.type]/5).
template <class T> struct X : D {
  int unqualified() { return m(0); }
  int through_this() { return this->m(0); }
  int named_base() { return D::m(0); }
  int this_base() { return this->D::m(0); }
  int braced() { return this->m({0}); }
  int parameter(X &x) { return x.m(0); }
  int in_lambda() {
    return [this](auto) { return this->m(0); }(0);
  }
  template <class U> int member_template(U) { return m(0); }
  int out_of_class();
  auto trailing() -> decltype(this->m(0)) { return this->m(0); }
};
template <class T> int X<T>::out_of_class() { return m(0); }
struct E {};
template <class T> struct Y : D, T {
  int with_dependent_base() { return this->m(0); }
};

int B::m(int, int b = 5) { return b; }
int B::m(long) { return 2; }
int B::amb(int, int b = 5) { return b; }
int B::amb(int) { return 2; }
int B::split(int, int b = 5, int) { return b; }
int B::split(long) { return 2; }
int B::operator()(int, int b = 5) { return b; }
int B::operator()(long) { return 2; }
int B::s(int, int b = 5) { return b; }
int B::s(long) { return 2; }
int B::size(int, int b = 5) { return b; }
char B::size(long) { return 2; }
int B::beside(int, int b = 5) { return b; }

int main() {
  CHECK(object(0), 2);
  CHECK(pointer(0), 2);
  CHECK(qualified(0), 2);
  CHECK(parens(0), 2);
  CHECK(ambiguous(0), 2);
  CHECK(partly(0), 2);
  CHECK(call_operator(0), 2);
  CHECK(static_member(0), 2);
  CHECK(own_beside(0), 2);
  CHECK(generic_lambda(0), 2);
  CHECK(Small<int>, 1);
  X<int> x;
  CHECK(x.unqualified(), 2);
  CHECK(x.through_this(), 2);
  CHECK(x.named_base(), 2);
  CHECK(x.this_base(), 2);
  CHECK(x.braced(), 2);
  CHECK(x.parameter(x), 2);
  CHECK(x.in_lambda(), 2);
  CHECK(x.member_template(0), 2);
  CHECK(x.out_of_class(), 2);
  CHECK(x.trailing(), 2);
  CHECK(Y<E>().with_dependent_base(), 2);
  // Outside of a template, after the redeclaration.
  D d;
  CHECK(d.m(0, 5), 5);
  if (!failed)
    printf("ok\n");
  return failed != 0;
}
