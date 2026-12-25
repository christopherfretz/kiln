// [module.interface]/2: a friend declaration in an exported class exports
// nothing, so an importer does not find the function by name; the error says
// why (WP-6408). Its note, at the module's declaration, is checked by
// `not_exported_friend_note_is_at_the_declaration` (kiln_driver,
// modules_bmi).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ module: fne:part=Inputs/friend-not-exported-part.cppm
//@ module: fne=Inputs/friend-not-exported.cppm
//@ skip(clang): clang 19 finds the functions that were declared first without `export`, clang 19 and 22 the one of the linkage specification; the text is kiln's own
//@ diag: 23:24 error "'g' is declared in module 'fne' but is not exported: a friend declaration does not export it"
//@ diag: 24:25 error "'g' is declared in module 'fne' but is not exported: a friend declaration does not export it"
//@ diag: 25:12 error "'lg' is declared in module 'fne' but is not exported: a friend declaration does not export it"
//@ diag: 26:13 error "'lg' is declared in module 'fne' but is not exported: a friend declaration does not export it"
//@ diag: 28:25 error "'h' is declared in module 'fne' but is not exported: a friend declaration does not export it"
//@ diag: 29:11 error "'lg' is declared in module 'fne' but is not exported: a friend declaration does not export it"
//@ diag: 29:11 error "no matching function for call to 'lg'"
//@ diag: 30:12 error "'pg' is declared in module 'fne' but is not exported: a friend declaration does not export it"
//@ diag: 31:12 error "use of undeclared identifier 'inner'"
import fne;
int f(plain_first::E pe, friend_first::E fe, LE le, PE qe) {
  int a = plain_first::g(pe);
  int b = friend_first::g(fe);
  int c = (lg)(le);
  int d = ::lg(le);
  int e = lg(le);
  int h = friend_first::h(&fe);
  int i = lg(1);
  int j = (pg)(qe);
  int k = (inner)(1);
  return a + b + c + d + e + h + i + j + k;
}
