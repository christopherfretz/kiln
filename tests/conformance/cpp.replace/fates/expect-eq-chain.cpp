// [cpp.subst]/1, [cpp.rescan]/1: a self-contained EXPECT_EQ-shaped chain of
// three invocations; the written `v1` is forwarded through two arguments
// and delivered once in the third, and stringized once by the second
// (spec/pp.md "Fates", KM-1 case 3).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: expect-eq-chain.record
struct AssertionResult { explicit operator bool() const; };
template <class A, class B>
AssertionResult CmpHelperEQ(const char *, const char *, const A &, const B &);
void fail_here();
#define GTEST_ASSERT_(expression, on_failure) \
  if (const AssertionResult gtest_ar = (expression)) ; else on_failure
#define EXPECT_PRED_FORMAT2(pred_format, v1, v2) \
  GTEST_ASSERT_(pred_format(#v1, #v2, v1, v2), fail_here())
#define EXPECT_EQ(val1, val2) EXPECT_PRED_FORMAT2(CmpHelperEQ, val1, val2)
void t(int v1, int v2) { EXPECT_EQ(v1, v2); }
