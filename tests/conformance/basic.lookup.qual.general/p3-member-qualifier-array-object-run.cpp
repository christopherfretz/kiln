// `a->A::m()` on an array of the current instantiation, instantiated: `A` is the member of
// the element's class, here a name of the dependent base ([basic.lookup.qual.general]/2,
// [temp.dep.type]) (WP-5817).
//@ expect: run
struct First { int m() { return 1; } };
struct Second { int m() { return 50; } };
struct X : First, Second { using A = Second; };
template <class T> struct Base : T {
  int f() { Base a[1]; return a->A::m(); }
  template <class U> struct Inner : T {
    int f() { Inner a[1]; return a->A::m(); }
  };
};
template <class T> struct Base<T *> : T {
  int f() { Base a[1]; return a->A::m(); }
};
int main() {
  if (Base<X>().f() != 50) return 1;
  if (Base<X>::Inner<int>().f() != 50) return 2;
  if (Base<X *>().f() != 50) return 3;
  return 0;
}
