// [temp.friend]/1, [namespace.memdef]/3, [module.unit]/7: the friends of
// the interface's class template are the first declarations of `n::Fresh`
// and `n::fresh`; the implementation unit's declarations are attached to
// the same module and redeclare them (spec/ast.md §4.4), so the friends a
// specialization instantiated after them declares redeclare them too.
//@ expect: compile-ok
//@ std: c++20
//@ module: pfj=Inputs/pattern-friend-pfj.cppm
module pfj;
namespace n { template <class U> class Fresh {}; void fresh(int); }
n::Fresh<int>* p; void g() { n::fresh(1); }
n::C<int> ci;
