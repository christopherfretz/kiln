// [dcl.link]/6: an extern "C" variable declared in two namespaces is one variable.
// A using-declaration keeps the declaration it named, whose array bound another
// namespace's declaration does not complete for it: as with functions
// (redeclared-after-using-several-scopes-run.cpp). clang 22 and 19 reject this
// too (WP-5941; the rule for several scopes is open, WP-6071).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:33 error "invalid application of 'sizeof' to an incomplete type 'int[]'"
// clang-format off
namespace p { extern "C" int wp5941_bound[]; }
namespace q { using p::wp5941_bound; }
namespace r { extern "C" int wp5941_bound[3]; }
namespace p { extern "C" int wp5941_bound[3]; }

int use() {
  return static_cast<int>(sizeof(q::wp5941_bound));
}
