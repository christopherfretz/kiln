// [basic.link]/8, [module.unit]/7: the block-scope declarations of several
// instantiations of a module's templates declare one variable or function,
// whichever unit instantiates them. The importer redeclares such a variable
// (docs/status/deviations.md; clang rejects two of the forms). WP-5751.
//@ expect: compile-ok
//@ std: c++20
//@ module: be_e=Inputs/block-extern-exported.cppm
//@ skip(clang): the variables that the importer redeclares
//@ strict-diags
import be_e;
static_assert(f(1) == 1 && f(1L) == 1 && lambda(1) == 1 && lambda(1L) == 1);
template int f(char);
Twice<int> twice;
template struct Twice<int>;
template struct Twice<char>;
int size = sizeof(Twice<long>);
template struct Twice<long>;
template struct Explicit<int>;
template struct Explicit<char>;
extern int tv;
extern int lv;
extern int tx;
extern int xv;
