// [dcl.attr.deprecated]/4, [temp.alias] (WP-4866): local use of a deprecated
// member alias template in clang 22 warns without an alias-instantiation note.
//@ expect: compile-ok
//@ requires: clang>=22
//@ strict-diags
//@ diag: 15:8 warning "'B' is deprecated: b"
//@ diag: 11:33 note "'B' has been explicitly marked deprecated here"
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
