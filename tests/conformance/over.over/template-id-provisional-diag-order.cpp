// [over.over]/1, /3, [temp.inst]/5, [basic.def.odr]/3, /7, [expr.const]/21:
// ordering commit points (`conv::implicit_convert`, explicit casts, unary,
// binary, conditional, discarded-value, and void-cast operands) commit a
// provisional early-resolved template-id at clang's timing so instantiation
// diagnostics precede later sibling errors in the same full-expression.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 39:17 error "static assertion failed due to requirement 'sizeof(long) == 0'"
//@ diag: 47:12 note "in instantiation of function template specialization 'f<long>' requested here"
//@ diag: 39:27 note "expression evaluates to '8 == 0'"
//@ diag: 47:32 error "invalid operands to binary expression ('bool' and 'S')"
//@ diag: 39:17 error "static assertion failed due to requirement 'sizeof(short) == 0'"
//@ diag: 48:16 note "in instantiation of function template specialization 'f<short>' requested here"
//@ diag: 39:27 note "expression evaluates to '2 == 0'"
//@ diag: 48:36 error "invalid operands to binary expression ('int (*)(short)' and 'S')"
//@ diag: 39:17 error "static assertion failed due to requirement 'sizeof(char) == 0'"
//@ diag: 49:10 note "in instantiation of function template specialization 'f<char>' requested here"
//@ diag: 39:27 note "expression evaluates to '1 == 0'"
//@ diag: 49:19 error "call to deleted constructor of 'D'"
//@ diag: 43:17 note "'D' has been explicitly marked deleted here"
//@ diag: 44:28 note "passing argument to parameter here"
//@ diag: 39:17 error "static assertion failed due to requirement 'sizeof(unsigned int) == 0'"
//@ diag: 50:12 note "in instantiation of function template specialization 'f<unsigned int>' requested here"
//@ diag: 39:27 note "expression evaluates to '4 == 0'"
//@ diag: 50:24 error "invalid operands to binary expression ('bool' and 'S')"
//@ diag: 39:17 error "static assertion failed due to requirement 'sizeof(unsigned long) == 0'"
//@ diag: 51:17 note "in instantiation of function template specialization 'f<unsigned long>' requested here"
//@ diag: 39:27 note "expression evaluates to '8 == 0'"
//@ diag: 51:39 error "invalid operands to binary expression ('S' and 'int')"
//@ diag: 39:17 error "static assertion failed due to requirement 'sizeof(unsigned short) == 0'"
//@ diag: 52:48 note "in instantiation of function template specialization 'f<unsigned short>' requested here"
//@ diag: 39:27 note "expression evaluates to '2 == 0'"
//@ diag: 52:67 error "invalid operands to binary expression ('int (*)(unsigned short)' and 'S')"
//@ diag: 39:17 error "static assertion failed due to requirement 'sizeof(signed char) == 0'"
//@ diag: 53:18 note "in instantiation of function template specialization 'f<signed char>' requested here"
//@ diag: 39:27 note "expression evaluates to '1 == 0'"
//@ diag: 53:14 error "invalid operands to binary expression ('S' and 'bool')"
template<class T> constexpr int f(T) {
  static_assert(sizeof(T) == 0);
  return 1;
}
struct S {};
struct D { D(); D(const D&) = delete; };
void take2(int (*)(char), D);

void order_tests(bool b, D d) {
  (void)((&f<long> == nullptr) + S{});
  (void)((b ? &f<short> : nullptr) + S{});
  take2(&f<char>, d);
  (void)(!&f<unsigned> + S{});
  (void)((void)&f<unsigned long>, S{} + 1);
  (void)(static_cast<int (*)(unsigned short)>(&f<unsigned short>) + S{});
  (void)(S{} + (&f<signed char> == nullptr));
}
