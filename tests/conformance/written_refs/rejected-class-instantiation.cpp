// [temp.spec.general]/5, [temp.explicit]/11. A rejected directive can
// identify a specialization and keep a written name of its own.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ written-refs: rejected-class-instantiation.refs
//@ diag: 14:20 error "duplicate explicit instantiation of 'C<int>'"
//@ diag: 13:20 note "previous explicit instantiation is here"
//@ diag: 15:27 error "explicit instantiation declaration (with 'extern') follows explicit instantiation definition"
//@ diag: 13:20 note "explicit instantiation definition is here"
namespace N { template<class T> struct C {}; }

template struct N::C<int>;
template struct N::C<int>;
extern template struct N::C<int>;
