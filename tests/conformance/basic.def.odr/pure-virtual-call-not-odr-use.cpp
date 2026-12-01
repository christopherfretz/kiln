// [basic.def.odr]/10, [temp.inst]/5: a pure virtual function named by an
// unqualified member access is called virtually, which does not odr-use it,
// so the definition of `B<int>::f` is not instantiated (its body would not
// compile); only a qualified-id (`B<int>::f()`) odr-uses it. kiln
// instantiated it (spec/abi.md "Emission query", the USED contract).
//@ strict-diags
template <class T> struct B { virtual void f() = 0; };
template <class T> void B<T>::f() { static_assert(sizeof(T) == 0, "instantiated"); }
struct D : B<int> { void f() override {} };
void g(B<int>* b) { b->f(); }
