// Open (WP-6341): calls of a dependent member name ([temp.dep.type]/5) in a
// form kiln does not look up at the instantiation. They keep the declaration
// the using-declaration named and do not use the default argument added
// after the template, as in clang 22 and 19. GCC 13, 14 and 16.1 use it: 5 in
// the first two lines. In the third line only an argument is type-dependent
// (ill-formed, no diagnostic required, [temp.res.general]/2): GCC gives 5 for
// the first four and rejects the last three as ambiguous. `t.m(0)` through
// the parameter itself, in the last line, gives 5 in kiln too (WP-5941 pins
// the open forms).
//@ expect: run
//@ std: c++20
//@ stdout: 2 2 2 2 2 2 2 2 2 2
//@ stdout: 2 2 2 2 2 2 2 2 2
//@ stdout: 2 2 2 2 2 2 2
//@ stdout: 5
//@ skip(clang): clang does not see the default argument in the last call
// clang-format off
extern "C" int printf(const char *, ...);
struct B {
  int m(int, int);
  int m(long);
  static int s(int, int);
  static int s(long);
};
struct D : B {
  using B::m;
  using B::s;
};
struct K {
  int k(const void *, int);
  int k(const void *, ...);
};
struct E : K {
  using K::k;
};
struct Holder {
  typedef D type;
  D d;
  static D sd;
};
D Holder::sd;
template <class T> struct Pair { T d; };
template <class T> struct N { typedef D Q; };
template <class T> D conv(T) { return D(); }

template <class T> int placeholder(T t) { auto d = t; return d.m(0); }
template <class T> int placeholder_ref(T t) { auto &d = t; return d.m(0); }
template <class T> int placeholder_fwd(T t) { auto &&d = t; return d.m(0); }
template <class T> int placeholder_ptr(T t) { auto *d = &t; return d->m(0); }
template <class T> int decltype_auto(T t) { decltype(auto) d = (t); return d.m(0); }
template <class T> int decltype_of(T t) { decltype(t) d; return d.m(0); }
template <class T> int member(T t) { auto d = t.d; return d.m(0); }
template <class T> int converted(T t) { auto d = conv(t); return d.m(0); }
template <class T> int binding(T t) { auto [d] = Pair<T>{t}; return d.m(0); }
template <class T> int range(T t) { T a[1] = {t}; int r = 0; for (auto &d : a) r = d.m(0); return r; }

template <class T> int capture(T t) { return [d = t]() mutable { return d.m(0); }(); }
template <class T> int aggregate(T t) { Pair<T> p{t}; return p.d.m(0); }
template <class T> int qualifier(T t) { return decltype(t)::s(0); }
template <class T> int nested_name(T) { return T::type::s(0); }
template <class T> int static_member(T) { return T::sd.m(0); }
template <class T> int member_type() { typename N<T>::Q d; return d.m(0); }
template <class T> int member_type_static() { return N<T>::Q::s(0); }
template <class T> struct Derived : N<T>::Q {
  int qualified() { return N<T>::Q::m(0); }
  int this_qualified() { return this->N<T>::Q::m(0); }
};

template <class T> struct Around {
  Around *next = nullptr;
  int k() { return 0; }
  T kt() { return 0; }
  int member_call() { D d; return d.m(k()); }
  int member_call_t() { D d; return d.m(kt()); }
  int lambda_call() { D d; return d.m(([] { return 0; }())); }
  int comma() { D d; return d.m((this->k(), 0)); }
  int this_argument() { E e; return e.k(this); }
  int this_member() { E e; return e.k(next); }
  int this_object() { E e; return e.k(&*this); }
};
template <class T> int parameter(T t) { return t.m(0); }
int B::m(int, int b = 5) { return b; }
int B::m(long) { return 2; }
int B::s(int, int b = 5) { return b; }
int B::s(long) { return 2; }
int K::k(const void *, int b = 5) { return b; }
int K::k(const void *, ...) { return 2; }

int main() {
  D d;
  Holder h;
  printf("%d %d %d %d %d %d %d %d %d %d\n", placeholder(d), placeholder_ref(d),
         placeholder_fwd(d), placeholder_ptr(d), decltype_auto(d),
         decltype_of(d), member(h), converted(0), binding(d), range(d));
  Derived<int> q;
  printf("%d %d %d %d %d %d %d %d %d\n", capture(d), aggregate(d),
         qualifier(d), nested_name(h), static_member(h), member_type<int>(),
         member_type_static<int>(), q.qualified(), q.this_qualified());
  Around<int> a;
  printf("%d %d %d %d %d %d %d\n", a.member_call(), a.member_call_t(),
         a.lambda_call(), a.comma(), a.this_argument(), a.this_member(),
         a.this_object());
  printf("%d\n", parameter(d));
}
