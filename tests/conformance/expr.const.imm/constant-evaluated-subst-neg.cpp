// [expr.const]/22: when a failing consteval call in a substituted manifestly
// constant-evaluated operand IS on the evaluated branch (atomic constraints,
// _BitInt widths, both shared and dependent-rebuilt), the enclosing constant
// evaluation must still reject it as non-constant (WP-4927).
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ diag: 21:17 error "substitution into constraint expression resulted in a non-constant expression"
//@ diag: 25:21 error "substitution into constraint expression resulted in a non-constant expression"
//@ diag: 29:11 error "expression is not an integral constant expression"
//@ diag: 34:11 error "expression is not an integral constant expression"
consteval int bad_ce() {
  const int* p = nullptr;
  return *p;
}
template <class T> consteval int dep_bad(T) {
  const int* p = nullptr;
  return *p;
}

template <class T>
concept C_sel = (sizeof(T) ? bad_ce() : 1) == 1;
static_assert(C_sel<int>);

template <class T>
concept C_sel_dep = (sizeof(T) ? dep_bad(T{}) : 1) == 1;
static_assert(C_sel_dep<int>);

template <class T> struct B_sel {
  _BitInt(sizeof(T) ? bad_ce() : 16) x;
};
B_sel<int> b1;

template <class T> struct B_sel_dep {
  _BitInt(sizeof(T) ? dep_bad(T{}) : 16) x;
};
B_sel_dep<int> b2;
