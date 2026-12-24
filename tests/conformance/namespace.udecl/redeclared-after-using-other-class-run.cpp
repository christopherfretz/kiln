// [temp.dep.type]/1, /5, [temp.res.general]/1: in a template, `N<T>` that
// is not the class being defined is a dependent class, so the name of its
// member is looked up at the instantiation and the call uses a default argument added
// after the template. GCC 13, 14 and 16.1 give the same answers; clang 22
// and 19 call the function without the default argument, or reject the call
// when there is no other. `X<T>` inside of X is the current instantiation:
// a member name in it is not dependent (WP-5941).
//@ expect: run
//@ std: c++20
//@ stdout: ok
//@ skip(clang): clang does not see the redeclaration's default argument
// clang-format off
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
  int one(int, int);
  template <class U> int t(U, int);
  template <class U> int t(U *);
  static int s(int, int);
  static int s(long);
  int operator()(int, int);
  int operator()(long);
};
struct D : B {
  using B::m;
  using B::s;
};
template <class T> struct N : B {
  using B::m;
  using B::one;
  using B::t;
  using B::s;
  using B::operator();
  struct Q : B {
    using B::m;
    using B::s;
  };
};
template <class T> using A = N<T>;

template <class T> struct Derived : N<T> {
  typedef N<T> Base;
  int qualified() { return N<T>::m(0); }
  int alone() { return N<T>::one(0); }
  int through_this() { return this->N<T>::m(0); }
  int alias() { return A<T>::m(0); }
  int own_typedef() { return Base::m(0); }
  int member_template() { return N<T>::template t<int>(0); }
  int is_static() { return N<T>::s(0); }
  int in_lambda() { return [](auto) { return N<T>::s(0); }(0); }
  int initializer = N<T>::s(0);
  int outside();
};
template <class T> int Derived<T>::outside() { return N<T>::m(0); }

template <class T> struct Alias : A<T> {
  int qualified() { return N<T>::m(0); }
  int alias() { return A<T>::m(0); }
};
template <class T> struct Member : N<T>::Q {
  int qualified() { return N<T>::Q::m(0); }
};

template <class T> int object() { N<T> n; return n.m(0); }
template <class T> int object_qualified() { N<T> n; return n.N<T>::m(0); }
template <class T> int derived_qualified() { Derived<T> x; return x.N<T>::m(0); }
template <class T> int temporary() { return N<T>().m(0); }
template <class T> int pointer() { N<T> n, *p = &n; return p->m(0); }
template <class T> int called() { N<T> n; return n(0); }
template <class T> int nested() { typename N<T>::Q q; return q.m(0); }
template <class T> int deduced() { auto n = N<T>(); return n.m(0); }
template <class T> int other_argument() { return N<T *>::s(0); }
template <class T> int variable = N<T>::s(0);

// The current instantiation, and another specialization of the same template.
template <class T> struct Own : B {
  using B::m;
  using B::s;
  using B::operator();
  struct Inner : B { using B::m; };
  Own() {}
  Own *next = nullptr;
  int zero = 0;
  int k() { return 0; }
  static Own make() { return Own(); }
  Own &operator*() { return *this; }

  // These do not depend: the call is the one of the definition.
  int own() { return Own<T>().m(0); }
  int own_name() { return Own().m(0); }
  int own_static() { return Own<T>::s(0); }
  int own_outside();
  int star() { return (*this).m(0); }
  int in_closure() { return [this] { return m(0); }(); }
  int variable() { Own x; return x.m(0); }
  int reference() { Own &x = *this; return x.m(0); }
  int member() { next = this; return next->m(0); }
  int cast() { return static_cast<Own &>(*this).m(0); }
  int argument() { return this->m(zero); }

  // These do.
  int other() { return Own<T *>().m(0); }
  int other_static() { return Own<T *>::s(0); }
  int inner() { Inner i; return i.m(0); }
  int placeholder() { auto p = this; return p->m(0); }
  int result() { return make().m(0); }
  int called() { return (*this)(0); }
  int conditional() { return (true ? *this : *next).m(0); }
  int own_operator() { return (**this).m(0); }
  int call_as_argument() { return this->m(k()); }
};
template <class T> int Own<T>::own_outside() { return Own<T>().m(0); }
template <class T, int I> struct Partial;
template <class T> struct Partial<T, 1> : B {
  using B::m;
  int own() { return Partial<T, 1>().m(0); }
  int other() { return Partial<T *, 1>().m(0); }
};

int B::m(int, int b = 5) { return b; }
int B::m(long) { return 2; }
int B::one(int, int b = 5) { return b; }
template <class U> int B::t(U, int b) { return b; }
template <class U> int B::t(U *) { return 2; }
int B::s(int, int b = 5) { return b; }
int B::s(long) { return 2; }
int B::operator()(int, int b = 5) { return b; }
int B::operator()(long) { return 2; }

int main() {
  Derived<int> d;
  CHECK(d.qualified(), 5);
  CHECK(d.alone(), 5);
  CHECK(d.through_this(), 5);
  CHECK(d.alias(), 5);
  CHECK(d.own_typedef(), 5);
  CHECK(d.member_template(), 2);
  CHECK(d.is_static(), 5);
  CHECK(d.in_lambda(), 5);
  CHECK(d.initializer, 5);
  CHECK(d.outside(), 5);
  CHECK(Alias<int>().qualified(), 5);
  CHECK(Alias<int>().alias(), 5);
  CHECK(Member<int>().qualified(), 5);
  CHECK(object<int>(), 5);
  CHECK(object_qualified<int>(), 5);
  CHECK(derived_qualified<int>(), 5);
  CHECK(temporary<int>(), 5);
  CHECK(pointer<int>(), 5);
  CHECK(called<int>(), 5);
  CHECK(nested<int>(), 5);
  CHECK(deduced<int>(), 5);
  CHECK(other_argument<int>(), 5);
  CHECK(variable<int>, 5);
  CHECK(Own<int>().own(), 2);
  CHECK(Own<int>().own_static(), 2);
  CHECK(Own<int>().own_outside(), 2);
  CHECK(Own<int>().own_name(), 2);
  CHECK(Own<int>().star(), 2);
  CHECK(Own<int>().in_closure(), 2);
  CHECK(Own<int>().variable(), 2);
  CHECK(Own<int>().reference(), 2);
  CHECK(Own<int>().member(), 2);
  CHECK(Own<int>().cast(), 2);
  CHECK(Own<int>().argument(), 2);
  CHECK(Own<int>().other(), 5);
  CHECK(Own<int>().other_static(), 5);
  CHECK(Own<int>().inner(), 5);
  CHECK(Own<int>().placeholder(), 5);
  CHECK(Own<int>().result(), 5);
  CHECK(Own<int>().called(), 5);
  CHECK(Own<int>().conditional(), 5);
  CHECK(Own<int>().own_operator(), 5);
  CHECK(Own<int>().call_as_argument(), 5);
  CHECK((Partial<int, 1>().own()), 2);
  CHECK((Partial<int, 1>().other()), 5);
  if (!failed)
    printf("ok\n");
}
