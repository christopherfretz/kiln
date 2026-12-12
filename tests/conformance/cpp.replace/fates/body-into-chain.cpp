// [cpp.subst]/1, [cpp.stringize]/2: the replacement-list token `h` of `F`
// is an argument of an EXPECT_EQ-shaped chain: delivered and stringized
// once per expansion of `F` (spec/pp.md "Fates", KM-1 case 10).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: body-into-chain.record
struct AssertionResult { explicit operator bool() const; };
template <class A, class B>
AssertionResult CmpHelperEQ(const char *, const char *, const A &, const B &);
void fail_here();
int g(int), h(int);
#define GTEST_ASSERT_(expression, on_failure) \
  if (const AssertionResult gtest_ar = (expression)) ; else on_failure
#define EXPECT_PRED_FORMAT2(pred_format, v1, v2) \
  GTEST_ASSERT_(pred_format(#v1, #v2, v1, v2), fail_here())
#define EXPECT_EQ(val1, val2) EXPECT_PRED_FORMAT2(CmpHelperEQ, val1, val2)
#define F(n) EXPECT_EQ(g(n), h(n))
void t() {
  F(1);
  F(2);
}
