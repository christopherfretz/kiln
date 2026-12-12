// WP-5147 through a module: the importer's specializations of the
// module's templates each name their own local static and static member
// in the types they form.
//@ module: mod_template_local_static=Inputs/mod_template_local_static.cppm
import mod_template_local_static;
int *use() {
  f1<int>(); f1<long>(); f3<int>(); f3<long>(); f5<int>(); f5<long>();
  C<int>::a();
  return C<long>::a();
}
