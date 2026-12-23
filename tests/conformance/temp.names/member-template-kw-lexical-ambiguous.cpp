// [temp.names]/5: ambiguous lexical-scope fallback after `.template` /
// `->template` on a concrete class object falls through to member lookup
// rather than diagnosing a non-template (WP-5530).
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang reports 'reference to ... is ambiguous' in the lexical-scope fallback; kiln falls back to 'no member named'
//@ strict-diags
//@ diag: 18:38 error "no member named 'q' in 'A'"
//@ diag: 19:36 error "no member named 'amb' in 'Z'"

namespace n1 { int q; int amb; }
namespace n2 { template<class> struct q; int amb; }
using namespace n1;
using namespace n2;

struct A {};
struct Z {};
int t_mixed(A c) { return c.template q<int>(1); }
int t_amb(Z c) { return c.template amb<int>(1); }
