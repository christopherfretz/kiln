// [namespace.udecl]/8, [class.qual]/2: outside a class, `using M::M;`
// names M's constructors, not its injected-class-name, so it is reported
// as a class member without the alias note a member type gets; a base's
// injected-class-name found through M (`using M::B;`) is a member type
// and gets the note.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:12 error "using declaration cannot refer to class member"
//@ diag: 17:14 error "using declaration cannot refer to class member"
//@ diag: 18:12 error "using declaration cannot refer to class member"
//@ diag: 18:9 note "use an alias declaration instead"
//@ diag: 20:10 error "using declaration cannot refer to class member"
struct B {};
struct M : B {};
void f() {
  using M::M;
  using ::M::M;
  using M::B;
}
using M::M;
