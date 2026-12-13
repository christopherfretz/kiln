// [expr.const]/18, [dcl.constexpr]: tracked odr-uses (inline or internal
// linkage) of out-of-line defaulted constructors and reading comparison
// operators before their escalating definitions are diagnosed at the first use
// (WP-4977).
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 40:29 error "immediate function 'InlCtor' used before it is defined"
//@ diag: 41:17 note "'InlCtor' defined here"
//@ diag: 41:17 note "'InlCtor' is an immediate constructor because the default initializer of 'x' contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 50:31 error "immediate function 'AnonCtor' used before it is defined"
//@ diag: 51:11 note "'AnonCtor' defined here"
//@ diag: 51:11 note "'AnonCtor' is an immediate constructor because the default initializer of 'x' contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 64:46 error "immediate function 'operator==' used before it is defined"
//@ diag: 65:24 note "'operator==' defined here"
//@ diag: 65:51 note "'operator==' is an immediate function because its body evaluates the address of a consteval function 'operator=='"
//@ diag: 80:49 error "immediate function 'operator==' used before it is defined"
//@ diag: 81:22 note "'operator==' defined here"
//@ diag: 81:50 note "'operator==' is an immediate function because its body evaluates the address of a consteval function 'operator=='"
//@ diag: 89:43 error "immediate function 'operator==' used before it is defined"
//@ diag: 90:13 note "'operator==' defined here"
//@ diag: 90:39 note "'operator==' is an immediate function because its body evaluates the address of a consteval function 'operator=='"
//@ diag: 71:56 error "immediate function 'operator==' used before it is defined"
//@ diag: 71:56 note "in instantiation of member function 'CTempl<int>::operator==' requested here"
//@ diag: 72:46 note "'operator==' defined here"
//@ diag: 72:73 note "'operator==' is an immediate function because its body evaluates the address of a consteval function 'operator=='"
//@ diag: 96:68 error "immediate function 'operator==' used before it is defined"
//@ diag: 96:68 note "in instantiation of member function 'STemplInline<int>::operator==' requested here"
//@ diag: 97:49 note "'operator==' defined here"
//@ diag: 97:82 note "'operator==' is an immediate function because its body evaluates the address of a consteval function 'operator=='"

consteval int sq(int x) { return x * x; }
int g;

// 1. Inline out-of-line defaulted constructor used before definition.
struct InlCtor {
  int x = sq(g);
  inline InlCtor();
};
InlCtor make_inl() { return InlCtor(); }
inline InlCtor::InlCtor() = default;

// 2. Class in an unnamed namespace with non-inline out-of-line defaulted ctor.
namespace {
struct AnonCtor {
  int x = sq(g);
  AnonCtor();
};
}
AnonCtor make_anon() { return AnonCtor(); }
AnonCtor::AnonCtor() = default;

// Reading member comparison.
struct MR {
  int v;
  consteval bool operator==(const MR &o) const { return v == o.v; }
};

// 3. Reading constexpr out-of-line defaulted operator== (plain and template).
struct CPlain {
  MR m;
  constexpr bool operator==(const CPlain &) const;
};
bool u_cplain(CPlain a, CPlain b) { return a == b; }
constexpr bool CPlain::operator==(const CPlain &) const = default;

template <class T> struct CTempl {
  MR m;
  constexpr bool operator==(const CTempl &) const;
};
bool u_ctempl(CTempl<int> a, CTempl<int> b) { return a == b; }
template <class T> constexpr bool CTempl<T>::operator==(const CTempl &) const = default;

// 4. Non-constexpr out-of-line defaulted reading operator== with tracked uses:
//    inline plain, unnamed namespace, and inline template member.
struct SInline {
  MR m;
  inline bool operator==(const SInline &) const;
};
bool u_sinline(SInline a, SInline b) { return a == b; }
inline bool SInline::operator==(const SInline &) const = default;

namespace {
struct SAnon {
  MR m;
  bool operator==(const SAnon &) const;
};
}
bool u_sanon(SAnon a, SAnon b) { return a == b; }
bool SAnon::operator==(const SAnon &) const = default;

template <class T> struct STemplInline {
  MR m;
  inline bool operator==(const STemplInline &) const;
};
bool u_stempl(STemplInline<int> a, STemplInline<int> b) { return a == b; }
template <class T> inline bool STemplInline<T>::operator==(const STemplInline &) const = default;
