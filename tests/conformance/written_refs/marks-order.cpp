// Lookup-time marks (spec/ast.md §18.17, WP-3918): each entry records how
// many declarations existed when its name's lookup ran, printed as the last
// written declaration then. A name looked up before and after a later
// declaration gets two marks ([basic.lookup.general]/2: a lookup sees the
// declarations that precede it). A member function body and a default
// member initializer are complete-class contexts ([class.mem.general]/7):
// their names are looked up when the outermost class is complete, so their
// marks are at its end (after `late`), also in a nested class. A lambda
// capture's name is looked up when the capture is processed.
//@ written-refs: marks-order.refs
//@ args: -fkiln-written-ref-marks
int f(int);
int a = f(1);
int f(long);
int b = f(2);
struct Outer {
  int get() { return late + Inner().deep(); }
  int init = late;
  struct Inner {
    int deep() { return late; }
  };
  static constexpr int late = 3;
};
int c = Outer().get();
int h() {
  int n = 1;
  return [n] { return n; }();
}
