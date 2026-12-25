export module member_qualifier_written_bound;
export {
struct B1 { int m() { return 4; } };
namespace N { using B = B1; }
template <class T> concept Any = true;
template <class, class> concept Two = true;
template <class> struct St { int m = 1; };
template <class T> struct C : T, B1 {
  struct H { int z; };
  C *a[8];
  int concept_id(H) { int k[Any<int>] = {}; return a[k[0]]->N::B::m(); }
  int concept_operand(H h) { int k[Any<__typeof__(h.z)>] = {}; return a[k[0]]->N::B::m(); }
  int concept_variable(H h) { auto i = h.z; int k[!Any<decltype(i)> + 1] = {}; return a[k[0]]->N::B::m(); }
  int concept_typedef(H h) { typedef __typeof__(h.z) I; int k[Two<int, I>] = {}; return a[k[0]]->N::B::m(); }
  int size(H) { int k[sizeof(St<int>)] = {}; return a[k[0]]->N::B::m(); }
  int size_operand(H h) { int k[sizeof(St<__typeof__(h.z)>)] = {}; return a[k[0]]->N::B::m(); }
};
}
