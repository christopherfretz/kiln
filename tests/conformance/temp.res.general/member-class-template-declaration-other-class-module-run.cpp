// [temp.res.general]/4: a member class template that a module interface names
// without `typename` through another class than the pattern's is deduced in the
// class the qualifier names, when it is instantiated by the importer.
//@ std: c++20
//@ expect: run
//@ module: other_class=Inputs/member_class_template_other_class.cppm
import other_class;
int main() {
  using M = Members<Y>;
  static_assert(__is_same(decltype(M::partial), P<Y *>::R<Z>));
  static_assert(__is_same(decltype(M::reference), const P<Y &&>::R<Z>));
  static_assert(__is_same(decltype(M::explicit_one), P<unsigned long>::R<Z>));
  static_assert(M::requires_known && !M::drops_out);
  if (M::partial.v != 203 || M::reference.v != 103 || M::explicit_one.v != 300) return 1;
  return M::allocated() == 203 && M::known() == 104 ? 0 : 2;
}
