// [module.interface]/2: a friend declaration in an exported class exports
// nothing, so an importer does not find the function by name; the error says
// why (WP-6408).
//@ expect: compile-fail
//@ std: c++20
//@ module: fne:part=Inputs/friend-not-exported-part.cppm
//@ module: fne=Inputs/friend-not-exported.cppm
//@ skip(clang): clang 19 finds the functions that were declared first without `export`, clang 19 and 22 the one of the linkage specification; the text is kiln's own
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
  return a + b + c + d + e + h + i + j;
}
