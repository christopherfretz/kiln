// [temp.constr.atomic]: the constraint of a member variable template. clang also
// reports the clause with the class R<long>; kiln reports the use only.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 19:19 error "constraints not satisfied for variable template 'v' [with T = int]"
//@ diag: 16:39 note "because substituted constraint expression is ill-formed: calling a private constructor of class 'C'"
template <class Z> struct R;
class C {
  C(int) {}
  friend struct R<int>;

public:
  C();
};
template <class Z> struct R {
  template <class T> requires (sizeof(C(1)) > 0) static constexpr int v = 1;
};
static_assert(R<int>::v<int> == 1);
int v2 = R<long>::v<int>;
