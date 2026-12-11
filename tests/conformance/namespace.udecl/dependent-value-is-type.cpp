// [temp.res.general]/5, [namespace.udecl]/1: a dependent using-declarator
// without `typename` that names a type once instantiated is ill-formed
// (clang err_using_dependent_value_is_type): a base's injected-class-name
// found as a member, a nested class and a typedef alike. With `typename`
// the same declarators are valid, and a value member is valid without it.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 22:12 error "dependent using declaration resolved to type without 'typename'"
//@ diag: 27:6 note "in instantiation of template class 'D<M>' requested here"
//@ diag: 15:8 note "target of using declaration"
//@ diag: 23:12 error "dependent using declaration resolved to type without 'typename'"
//@ diag: 17:9 note "target of using declaration"
//@ diag: 24:12 error "dependent using declaration resolved to type without 'typename'"
//@ diag: 18:10 note "target of using declaration"
struct B {};
struct M : B {
  using type = int;
  struct S {};
  static int v;
};
template <class T> struct D : T {
  using T::B;
  using T::type;
  using T::S;
  using T::v;
};
D<M> d;
template <class T> struct OK : T {
  using typename T::B;
  using typename T::type;
  using typename T::S;
  using T::v;
  B *p;
  type t;
  S s;
};
OK<M> ok;
