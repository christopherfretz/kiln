// [temp.friend]/1, [temp.inst]: substituting a qualified friend class
// template's own head during class template instantiation diagnoses hard
// substitution errors (matching clang++-19 and clang++-22; WP-3782).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:23 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 15:11 note "in instantiation of template class 'N::S<int>' requested here"

namespace N {
  template<int k> struct X;
  template<class W> struct S {
    template<typename W::no_such k> friend struct N::X;
  };
}
N::S<int> inst;
