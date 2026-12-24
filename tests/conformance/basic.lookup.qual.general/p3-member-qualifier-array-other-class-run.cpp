// [basic.lookup.qual.general]/2: `J` of `a->J::Q::m()` is found in `K`, the class of the
// array's elements, and nowhere else. The type of `a` is dependent (its bound is), the
// class is not, so the definition finds the name there (WP-5792).
//@ expect: run
//@ exit: 2
struct B2 { int m() { return 2; } };
struct K : B2 { struct J { using Q = B2; }; };
struct X {};
template <class T> struct C : T {
  int f() { K a[sizeof(T)]; return a->J::Q::m(); }
};
int main() { return C<X>().f(); }
