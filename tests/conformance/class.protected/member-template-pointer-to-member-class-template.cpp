// [class.protected]/1, [class.access.base]/5, [expr.unary.op]/3: inside a
// member template of a class template `D<X>` deriving from a non-dependent
// base `B`, `&D::m` names `B`'s protected member template through the
// specialization `D<int>`, so the pointer to member is accessible there
// (as a target-typed address, a pointer-to-member of `B`, an overloaded
// member function, and a non-type template argument for a dependent
// parameter); `&B::m` names it through `B` and stays inaccessible. kiln
// checked the non-dependent `&D::m` against the class template's pattern
// rather than the specialization, and rejected it unless written
// references were recorded (WP-5109). Verified against clang 19 and 22.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 36:29 error "'m' is a protected member of 'B'"
//@ diag: 41:61 note "in instantiation of function template specialization 'D<char>::bad<int>' requested here"
//@ diag: 22:27 note "must name member using the type of the current context 'D<char>'"
//@ diag: 37:30 error "'f' is a protected member of 'B'"
//@ diag: 23:8 note "must name member using the type of the current context 'D<char>'"
//@ diag: 38:14 error "'m' is a protected member of 'B'"
//@ diag: 22:27 note "must name member using the type of the current context 'D<char>'"
class B {
protected:
  template <class T> void m(T *) {}
  void f(int *) {}
  void f(long *) {}
};
template <class T, void (B::*)(T *)> struct X {};
template <class Y> struct D : B {
  template <class T> void r() {
    void (D::*q)(T *) = &D::m;
    void (B::*q2)(T *) = &D::m;
    void (D::*q3)(T *) = &D::f;
    X<T, &D::m> x;
    (void)q; (void)q2; (void)q3; (void)x;
  }
  template <class T> void bad() {
    void (B::*q)(T *) = &B::m;
    void (B::*q3)(T *) = &B::f;
    X<T, &B::m> x;
  }
};
void i() { D<int>().r<int>(); D<int>().r<long>(); D<char>().bad<int>(); }
