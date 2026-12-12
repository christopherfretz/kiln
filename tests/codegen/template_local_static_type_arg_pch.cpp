//@ pch: Inputs/template_local_static_type_arg_pch.h
// WP-5147 through a PCH: the templates' types naming their local statics
// and static members (also bound to a reference parameter) are dependent
// in the snapshot, so each specialization formed after it is restored
// names its own static (`f1<char>` and `g1<char>` were formed in the
// prefix).
int *use() {
  f1<int>(); f1<long>(); f3<int>(); f3<long>(); f5<int>(); f5<long>();
  g1<int>(); g1<long>(); g3<int>(); g3<long>(); g5<int>(); g5<long>();
  C<int>::a(); C<long>::a(); C<int>::d(); C<long>::d();
  return before_pch();
}
