// [dcl.pre], [class.mem.general]/1, [dcl.typedef], [namespace.udir],
// [namespace.udecl], [enum.udecl] (WP-4883): empty and non-empty
// attribute-specifier-seqs before alias-declarations and alias templates
// across class, namespace, and block scopes, plus valid controls for
// post-identifier alias attributes, using-declarations, using-directives,
// and using-enum-declarations.
//@ std: c++23
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 46:1 error "an attribute list cannot appear here"
//@ diag: 47:1 error "an attribute list cannot appear here"
//@ diag: 48:1 error "an attribute list cannot appear here"
//@ diag: 49:1 error "an attribute list cannot appear here"
//@ diag: 50:1 error "an attribute list cannot appear here"
//@ diag: 51:1 error "an attribute list cannot appear here"
//@ diag: 52:1 error "an attribute list cannot appear here"
//@ diag: 53:1 error "an attribute list cannot appear here"
//@ diag: 54:1 error "an attribute list cannot appear here"
//@ diag: 55:1 error "an attribute list cannot appear here"
//@ diag: 56:19 error "an attribute list cannot appear here"
//@ diag: 57:1 error "an attribute list cannot appear here"
//@ diag: 58:19 error "an attribute list cannot appear here"
//@ diag: 59:19 error "an attribute list cannot appear here"
//@ diag: 60:19 error "an attribute list cannot appear here"
//@ diag: 61:19 error "an attribute list cannot appear here"
//@ diag: 64:3 error "an attribute list cannot appear here"
//@ diag: 68:3 error "an attribute list cannot appear here"
//@ diag: 69:3 error "an attribute list cannot appear here"
//@ diag: 70:3 error "an attribute list cannot appear here"
//@ diag: 71:3 error "an attribute list cannot appear here"
//@ diag: 72:3 error "an attribute list cannot appear here"
//@ diag: 73:3 error "an attribute list cannot appear here"
//@ diag: 74:3 error "an attribute list cannot appear here"
//@ diag: 75:3 error "an attribute list cannot appear here"
//@ diag: 76:3 error "an attribute list cannot appear here"
//@ diag: 77:3 error "an attribute list cannot appear here"
//@ diag: 78:3 error "an attribute list cannot appear here"
//@ diag: 79:3 error "an attribute list cannot appear here"

struct D {};
namespace N { int x; }
enum class E { a };

// Namespace scope alias-declarations and alias templates.
[[]] using NsZ1 = D;
[[ ]] using NsZ2 = D;
[[]][[]] using NsZ3 = D;
[[,]] using NsZ4 = D;
[[maybe_unused]] using NsZ5 = D;
[[unknown_attr]] using NsZ6 = D;
alignas(int) using NsZ7 = D;
alignas(16) [[]] using NsZ8 = D;
[[]] alignas(16) using NsZ9 = D;
__attribute__(()) using NsZ10 = D;
__attribute__(()) [[]] using NsZ11 = D;
[[]] __attribute__(()) using NsZ12 = D;
template<class T> [[]] using NsAT1 = T;
template<class T> [[ ]] using NsAT2 = T;
template<class T> [[maybe_unused]] using NsAT3 = T;
template<class T> alignas(int) using NsAT4 = T;

namespace M {
  [[]] using InNs = D;
}

void block_scope() {
  [[]] using B1 = D;
  [[ ]] using B2 = D;
  [[]][[]] using B3 = D;
  [[,]] using B4 = D;
  [[maybe_unused]] using B5 = D;
  [[unknown_attr]] using B6 = D;
  [[likely]] using B7 = D;
  alignas(int) using B8 = D;
  alignas(16) [[]] using B9 = D;
  [[]] alignas(16) using B10 = D;
  __attribute__(()) using B11 = D;
  [[]] __attribute__(()) using B12 = D;

  // Valid controls at block scope.
  using GoodB [[]] = D;
  [[]] using N::x;
  [[]] using namespace N;
  [[]] using enum E;
  __attribute__(()) using N::x;
  __attribute__(()) using namespace N;
  __attribute__(()) using enum E;
  B1 b1;
  GoodB gb;
  (void)b1;
  (void)gb;
}

// Valid controls at namespace scope.
using GoodNs [[]] = D;
using GoodNs2 [[maybe_unused]] = D;
template<class T> using GoodNsAT [[]] = T;
[[]] using N::x;
[[]] using namespace N;
[[]] using enum E;
__attribute__(()) using N::x;
__attribute__(()) using namespace N;
__attribute__(()) using enum E;

// Recovery: aliases and alias templates are still declared.
NsZ1 nsz1;
NsZ10 nsz10;
NsAT1<int> nsat1;
M::InNs inns;
GoodNs gns;
GoodNsAT<int> gnsat;
