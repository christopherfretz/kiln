// [temp.over.link], [expr.prim.req.nested]. The constraint occurs in the
// type of a member template's non-type parameter (WP-5771).
//@ expect: ir
//@ std: c++20
//@ skip(gcc): this compares LLVM IR
// Clang 19 rejects sizeof(U) in the template head. Clang 22 keeps
// the dependent operand in the name, as does kiln.
//@ requires: clang>=22
struct X {};
template <bool> struct B {};
template <class T> struct M {
  template <class U, B<requires { requires sizeof(T) == 1 && sizeof(U) == 4; }> *p = nullptr> int head(U) { return 1; }
};
void use() {
  M<X>().head(1);
}
