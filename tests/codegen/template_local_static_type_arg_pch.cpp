//@ pch: Inputs/template_local_static_type_arg_pch.h
// WP-5147 through a PCH: the templates' types naming their local statics
// and static member are dependent in the snapshot, so each specialization
// formed after it is restored names its own static (`f1<char>` was formed
// in the prefix).
int *use() {
  f1<int>(); f1<long>(); f3<int>(); f3<long>(); f5<int>(); f5<long>();
  C<int>::a(); C<long>::a();
  return before_pch();
}
