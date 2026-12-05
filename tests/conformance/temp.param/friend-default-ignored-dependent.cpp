// [temp.param]/12: a default is prohibited on a friend class template
// even when a dependent qualifier leaves its binding unresolved.
//@ expect: compile-fail
//@ skip(clang): Clang ignores the dependent qualified friend and accepts the default
//@ args: -Wno-unsupported-friend
//@ strict-diags
//@ diag: 11:19 error "default template argument not permitted on a friend template"
//@ diag: 12:17 error "default template argument not permitted on a friend template"
//@ diag: 14:19 error "default template argument not permitted on a friend template"
template<class T> struct Owner {
  template <class U = int> friend struct T::W;
  template <int U = 0> friend struct T::template Z<int>::W;
  template <class U> friend struct T::template Z<U>::W;
  template <class = int> friend struct T::template Z<int>::Other;
};
