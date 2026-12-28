// [basic.link]/8, [module.unit]/7: a block-scope declaration in a function of
// another named module that the module does not export declares a function or
// variable of that module: a declaration of its name in the importer does not
// redeclare it, whatever its type or kind. As clang; [dcl.meaning.general]/3.5
// reserves the name in the scope, and GCC rejects the block-scope declaration.
// A friend that an instantiation of the module's class template declares is no
// redeclaration of the importer's block-scope declaration, nor sees one in a
// partition that the importer does not. WP-5751.
//@ expect: run
//@ std: c++20
//@ module: be_o:part=Inputs/block-extern-other-part.cppm
//@ module: be_o=Inputs/block-extern-other.cppm
//@ stdout: 1 2 3 4 5
#include <cstdio>
import be_o;
extern long v;
long v = 1;
long w = 2;
namespace kind {}
template <class T> class klass;
template <class T> concept concept_ = true;
enum E { en };
long redecl(int) { return 3; }
int block_user() { long block(int); return static_cast<int>(block(0)); }
long block(int) { return 4; }
namespace n { void k() { int hook(int); int hookdef(int); } }
n::Set<int> s;
n::Def<int> d;
n::Part<int> p;
struct Arg {};
n::Def<Arg> da;
namespace { struct T { friend long other_unit(int); }; }
int main() { std::printf("%ld %ld %ld %d %d\n", v, w, redecl(0), block_user(), 5); }
