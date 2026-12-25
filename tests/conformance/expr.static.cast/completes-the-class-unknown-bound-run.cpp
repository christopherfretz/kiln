// [expr.static.cast]/2, [temp.inst]/2: a `static_cast` to a reference to an
// array of unknown bound does not instantiate the element class, whose
// definition is ill-formed at that point (WP-6353).
//@ expect: run
//@ std: c++14
//@ stdout: 2 2 2
extern "C" int printf(const char *, ...);
struct Late;
template <class T> struct Node {
  T t;
};
struct Tab {
  static Node<Late> tab[];
  static Node<Late> (&get())[];
  static Node<Late> (&&rget())[];
  static const Node<Late> (&cget())[];
};
Node<Late> (&Tab::get())[] { return static_cast<Node<Late> (&)[]>(tab); }
Node<Late> (&&Tab::rget())[] { return static_cast<Node<Late> (&&)[]>(tab); }
const Node<Late> (&Tab::cget())[] { return static_cast<const Node<Late> (&)[]>(tab); }
struct Late {
  int v;
};
Node<Late> Tab::tab[] = {{{1}}, {{2}}};
int main() { printf("%d %d %d\n", Tab::get()[1].t.v, Tab::rget()[1].t.v, Tab::cget()[1].t.v); }
