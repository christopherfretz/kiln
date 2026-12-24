// Written references in the attributes of a member function's out-of-class
// definition are recorded for the specialization whose member takes them
// (WP-4505, spec/ast.md §18.8).
//@ written-refs: member-definition-attributes.refs
template <class T> struct C {
  using Type = int;
  static constexpr int Boundary = 32;
  static void align();
  static void operand();
  __attribute__((aligned(sizeof(typename C<T>::Type) * 4))) static void both();
  static void note();
  static void when(int);
  static int same;
};
template <class T> __attribute__((aligned(C<T>::Boundary))) void C<T>::align() {}
template <class T> __attribute__((aligned(sizeof(typename C<T>::Type) * 8), aligned(sizeof(typename C<T>::Type) * 8))) void C<T>::operand() {}
template <class T> __attribute__((aligned(C<T>::Boundary))) void C<T>::both() {}
template <class T> __attribute__((annotate("a", C<T>::Boundary))) void C<T>::note() {}
template <class T> __attribute__((diagnose_if(C<T>::Boundary == 32, "when", "warning"))) void C<T>::when(int) {}
template <class T> __attribute__((annotate("b", sizeof(typename C<T>::Type)))) int C<T>::same = 1;
int use() { C<int>::align(); C<int>::operand(); C<int>::both(); C<int>::note(); return C<int>::same; }
