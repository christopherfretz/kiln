// The printed lookup-time mark skips the declarations an instantiation
// made (spec/ast.md §18.16.4, WP-3918): `Outer<int>`'s injected friends
// and their template parameter, the requires-expression's parameters
// substituted to check `Addable<int>`, and `Box`'s implicit deduction
// guides. Each name after them prints the variable declared just before
// it, the last declaration written in the source.
//@ written-refs: marks-inst.refs
//@ args: -fkiln-written-ref-marks
//@ std: c++20
template <class T> struct Outer {
  template <class U> friend struct Helper;
  friend void touch(Outer) {}
};
template <class T> concept Addable = requires(T a, T b) { a + b; };
template <class T> requires Addable<T> int twice(T t) { return t + t; }
template <class T> struct Box { Box(T) {} };
void run() {
  Outer<int> o;
  (void)o;
  int r = twice(1);
  (void)r;
  Box b(2);
  (void)b;
}
