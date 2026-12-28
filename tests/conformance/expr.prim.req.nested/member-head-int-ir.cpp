// [temp.over.link], [expr.prim.req.nested]. The constraint occurs in the
// type of a member template's non-type parameter (WP-5771).
//@ expect: ir
//@ std: c++20
//@ skip(gcc): this compares LLVM IR
// WP-6580. As on main, kiln retains the nested requirement in the name.
// _ZN1MIiE4headIiTnP1BIXrqQaaeqLm4ELi1EeqstT_Li4EEEELPS2_ILb0EE0EEEiS3_
// Clang 19 and 22 and GCC 16 use _ZN1MIiE4headIiLP1BILb0EE0EEEiT_.
//@ xfail(kiln): WP-6580 follow-up, the false left operand does not fold the template parameter type to B<false> *
struct X {};
template <bool> struct B {};
template <class T> struct M {
  template <class U, B<requires { requires sizeof(T) == 1 && sizeof(U) == 4; }> *p = nullptr> int head(U) { return 1; }
};
void use() {
  M<int>().head(1);
}
