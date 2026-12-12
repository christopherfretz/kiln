// [dcl.attr.deprecated]/4, [temp.alias] (WP-4866): local use of a deprecated
// member alias template in clang 19 carries an alias-instantiation note.
//@ expect: compile-ok
//@ requires: clang<22
//@ strict-diags
//@ diag: 16:8 warning "'B' is deprecated: b"
//@ diag: 16:8 note "in instantiation of template type alias 'B' requested here"
//@ diag: 12:33 note "'B' has been explicitly marked deprecated here"
struct [[deprecated("x")]] Old {};
struct S {
    template<class T> using A = Old;
    template<class T> using B [[deprecated("b")]] = Old;
};
void f() {
    S::A<int> a;
    S::B<int> b;
    (void)a;
    (void)b;
}
