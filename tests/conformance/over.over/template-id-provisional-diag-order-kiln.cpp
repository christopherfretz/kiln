// [over.over]/1, /3, [temp.inst]/5, [basic.def.odr]/3, /7:
// sibling-error cases where clang suppresses instantiation of the provisional
// template-id after an earlier error in the same full-expression, whereas kiln
// commits the remaining provisional template-id at the full-expression boundary
// (or on the argument / comma operand) and diagnoses both the sibling error and
// the instantiation error.
//@ skip(clang): clang suppresses instantiation of the provisional template-id after an earlier error in the same full-expression
//@ expect: compile-fail
//@ strict-diags
//@ diag: 54:8 error "call to deleted constructor of 'D'"
//@ diag: 48:17 note "'D' has been explicitly marked deleted here"
//@ diag: 49:12 note "passing argument to parameter here"
//@ diag: 44:17 error "static assertion failed due to requirement 'sizeof(long) == 0'"
//@ diag: 54:12 note "in instantiation of function template specialization 'f<long>' requested here"
//@ diag: 44:27 note "expression evaluates to '8 == 0'"
//@ diag: 55:25 error "invalid operands to binary expression ('S' and 'int')"
//@ diag: 44:17 error "static assertion failed due to requirement 'sizeof(short) == 0'"
//@ diag: 55:11 note "in instantiation of function template specialization 'f<short>' requested here"
//@ diag: 44:27 note "expression evaluates to '2 == 0'"
//@ diag: 56:14 error "invalid operands to binary expression ('S' and 'int')"
//@ diag: 44:17 error "static assertion failed due to requirement 'sizeof(char) == 0'"
//@ diag: 56:20 note "in instantiation of function template specialization 'f<char>' requested here"
//@ diag: 44:27 note "expression evaluates to '1 == 0'"
//@ diag: 57:18 error "invalid operands to binary expression ('S' and 'int')"
//@ diag: 44:17 error "static assertion failed due to requirement 'sizeof(unsigned int) == 0'"
//@ diag: 57:24 note "in instantiation of function template specialization 'f<unsigned int>' requested here"
//@ diag: 44:27 note "expression evaluates to '4 == 0'"
//@ diag: 58:35 error "invalid operands to binary expression ('S' and 'int')"
//@ diag: 44:17 error "static assertion failed due to requirement 'sizeof(unsigned long) == 0'"
//@ diag: 58:41 note "in instantiation of function template specialization 'f<unsigned long>' requested here"
//@ diag: 44:27 note "expression evaluates to '8 == 0'"
//@ diag: 59:11 error "no matching function for call to 'und'"
//@ diag: 51:5 note "candidate function not viable: no overload of 'f' matching 'int *' for 1st argument"
//@ diag: 44:17 error "static assertion failed due to requirement 'sizeof(unsigned short) == 0'"
//@ diag: 59:16 note "in instantiation of function template specialization 'f<unsigned short>' requested here"
//@ diag: 44:27 note "expression evaluates to '2 == 0'"
//@ diag: 60:11 error "call to deleted constructor of 'D'"
//@ diag: 48:17 note "'D' has been explicitly marked deleted here"
//@ diag: 50:15 note "passing argument to parameter here"
//@ diag: 44:17 error "static assertion failed due to requirement 'sizeof(unsigned char) == 0'"
//@ diag: 60:14 note "in instantiation of function template specialization 'f<unsigned char>' requested here"
//@ diag: 44:27 note "expression evaluates to '1 == 0'"
template<class T> constexpr int f(T) {
  static_assert(sizeof(T) == 0);
  return 1;
}
struct S {};
struct D { D(); D(const D&) = delete; };
void take(D, int (*)(long));
void take_uc(D, int (*)(unsigned char));
int und(int*);

void order_after_error(D d) {
  take(d, &f<long>);
  (void)(&f<short>, S{} + 1);
  (void)(S{} + 1, &f<char>);
  auto p1 = (S{} + 1, &f<unsigned>);
  int (*p2)(unsigned long) = (S{} + 1, &f<unsigned long>);
  int x = und(&f<unsigned short>);
  take_uc(d, f<unsigned char>);
}
