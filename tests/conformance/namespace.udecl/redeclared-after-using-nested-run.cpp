// [temp.nondep]/1, [temp.res.general]/2: while a call in a template is
// substituted, its argument instantiates another template with a call of its
// own. Each of the two sees the redeclarations its own form lets it see: a
// call without a dependent name or argument, those before its template; one
// with a dependent argument, those before the instantiation. GCC 13, 14 and 16.1 give the same answers
// except for `d(0)`, which they look up again; clang 22 and 19 do not see
// the default argument in the latter (WP-5941).
//@ expect: run
//@ std: c++20
//@ stdout: ok
//@ skip(clang): clang does not see the redeclaration's default argument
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
  int operator()(int, int);
  int operator()(long);
};
struct D : B {
  using B::m;
  using B::operator();
};

int inner;
// The return types are deduced, so that a call instantiates the body.
template <class T> auto fixed(T t) {
  D d;
  inner = d.m(0);
  return t;
}
template <class T> auto open(T t) {
  D d;
  inner = d.m(t);
  return t;
}

// The outer call has no dependent argument: it is an int.
template <class T> int fixed_open(T t) {
  D d;
  return d.m((void(open(t)), 0));
}
template <class T> int fixed_fixed(T t) {
  D d;
  return d.m((void(fixed(t)), 0));
}
template <class T> int call_open(T t) {
  D d;
  return d((void(open(t)), 0));
}
template <class T> struct Member : D {
  int fixed_open(T t) { return this->m((void(open(t)), 0)); }
  int unqualified(T t) { return m((void(open(t)), 0)); }
};
// The outer call has a dependent argument.
template <class T> int open_fixed(T t) {
  D d;
  return d.m(fixed(t));
}
template <class T> int open_open(T t) {
  D d;
  return d.m(open(t));
}
template <class T> int call_fixed(T t) {
  D d;
  return d(fixed(t));
}
// Two calls, one inside the other, in one template.
template <class T> int open_in_fixed(T t) {
  D d;
  return d.m((void(inner = d.m(t)), 0));
}
template <class T> int fixed_in_open(T t) {
  D d;
  return d.m((void(inner = d.m(0)), t));
}

int B::m(int, int b = 5) { return b; }
int B::m(long) { return 2; }
int B::operator()(int, int b = 5) { return b; }
int B::operator()(long) { return 2; }

int main() {
#define BOTH(call, outer, nested) \
  inner = 0;                      \
  CHECK(call, outer);             \
  CHECK(inner, nested)
  BOTH(fixed_open(0), 2, 5);
  BOTH(fixed_fixed(0), 2, 2);
  BOTH(call_open(0), 2, 5);
  BOTH(Member<int>().fixed_open(0), 2, 5);
  BOTH(Member<int>().unqualified(0), 2, 5);
  BOTH(open_fixed(0), 5, 2);
  BOTH(open_open(0), 5, 5);
  BOTH(call_fixed(0), 5, 2);
  BOTH(open_in_fixed(0), 2, 5);
  BOTH(fixed_in_open(0), 5, 2);
  if (!failed)
    printf("ok\n");
  return failed;
}
