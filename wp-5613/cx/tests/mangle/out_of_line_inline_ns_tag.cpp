// WP-4292: Itanium mangling for out-of-line definitions of non-template tags
// declared inside inline namespaces (and control cases for class templates and
// forward-declared-only tags that keep the inline namespace).

namespace L {
struct Direct {};
inline namespace v1 {
struct C;
struct CRedecl;
struct FwdOnly;
struct InV1 {};
union U;
enum E : int;
enum class SE : int;
enum E_fwd : int;
enum class SE_fwd : int;
struct Outer;
struct Stay {
  struct Inner;
};
template <class T> struct TC;
template <class T> struct TC2;
} // namespace v1
} // namespace L

// Declared before the out-of-line definition, referenced after.
void takeBeforeDecl(L::C &);
void takeBeforeDeclDefAfter(L::C &);

struct L::C {
  int field;
  static int s;
  C() : field(0) {}
  C(int x) : field(x) {}
  virtual ~C();
  virtual int f();
  int g();
  static int sf();
  template <class T> int mt(T);
};
int L::C::s = 7;
L::C::~C() {}
int L::C::f() { return field; }
int L::v1::C::g() { return field + 1; }
int L::C::sf() { return s; }
template <class T> int L::C::mt(T x) { return static_cast<int>(x); }

// Non-defining redeclaration inside the inline namespace after the definition
// does not override the definition's enclosing namespace.
struct L::CRedecl {
  virtual ~CRedecl();
  int f();
};
L::CRedecl::~CRedecl() {}
int L::CRedecl::f() { return 1; }
namespace L {
inline namespace v1 {
struct CRedecl;
}
} // namespace L
void takeAfterRedecl(L::CRedecl &) {}

void takeBeforeDeclDefAfter(L::C &) {}
void takeAfter(L::C &) {}
void takeAfterV1(L::v1::C &) {}
void takeFwdOnly(L::FwdOnly &) {}

union L::U {
  int a;
  double b;
};
enum L::E : int { e0 = 1 };
enum class L::SE : int { se0 = 2, se1 = 3 };

// Non-defining enum redeclaration inside the inline namespace after definition.
namespace L {
inline namespace v1 {
enum E : int;
}
} // namespace L

void takeU(L::U &) {}
void takeE(L::E) {}
void takeSE(L::SE) {}
void takeEfwd(L::E_fwd) {}
void takeSEfwd(L::SE_fwd) {}

template <L::SE V> void takeEnumNTTP() {}

// Nested classes inside out-of-line vs in-inline-namespace outer classes.
struct L::Outer {
  struct Inner;
};
struct L::Outer::Inner {
  virtual ~Inner();
  int f();
};
L::Outer::Inner::~Inner() {}
int L::Outer::Inner::f() { return 1; }
void takeOuterInner(L::Outer::Inner &) {}

struct L::Stay::Inner {
  virtual ~Inner();
  int f();
};
L::Stay::Inner::~Inner() {}
int L::Stay::Inner::f() { return 2; }
void takeStayInner(L::Stay::Inner &) {}

// Inheriting constructor from out-of-line defined class.
struct InheritD : L::C {
  using L::C::C;
};

// Nested inline namespaces: each level matches the definition's qualifier.
namespace N {
inline namespace v1 {
inline namespace v2 {
struct C1;
struct C2;
struct C3;
} // namespace v2
} // namespace v1
} // namespace N
struct N::C1 {
  int f();
};
int N::C1::f() { return 1; }
struct N::v1::C2 {
  int f();
};
int N::v1::C2::f() { return 2; }
struct N::v1::v2::C3 {
  int f();
};
int N::v1::v2::C3::f() { return 3; }
void takeN(N::C1 &, N::C2 &, N::C3 &) {}

// Global inline namespace defined out-of-line in global namespace.
inline namespace g_v1 {
struct GC;
}
struct ::GC {
  int f();
};
int ::GC::f() { return 4; }
void takeGC(GC &) {}

// Standard namespace `St` abbreviation for out-of-line tag in `std`, vs
// template specialization staying in `std::__1`.
namespace std {
inline namespace __1 {
struct StdTag;
template <class T> struct StdTpl;
} // namespace __1
} // namespace std
struct std::StdTag {
  int f();
};
int std::StdTag::f() { return 5; }
template <class T> struct std::StdTpl {
  int f() { return 6; }
};
void takeStd(std::StdTag &, std::StdTpl<int> &) {}

// Reopened namespace inside inline namespace.
namespace A {
inline namespace I {
namespace R {
struct RC;
enum RE : int;
} // namespace R
} // namespace I
namespace R {
struct RC {
  int f();
};
int RC::f() { return 7; }
enum RE : int { re0 };
} // namespace R
} // namespace A
void takeReopen(A::R::RC &, A::R::RE) {}

// Tagged inline namespace: out-of-line definition in enclosing namespace drops
// the inline namespace and its abi_tag.
namespace AT {
inline namespace __attribute__((abi_tag("t1"))) v1 {
struct Tagged;
}
} // namespace AT
struct AT::Tagged {
  int x;
};
AT::Tagged makeTagged() { return {}; }
void takeTagged(AT::Tagged &) {}

// Class templates and specializations ALWAYS keep the primary template's
// inline namespace context (`1L2v1`).
template <class T> struct L::TC {
  struct Inner {
    int f() { return 10; }
  };
  virtual ~TC() {}
  int m() { return 11; }
};
template <> struct L::TC<double> {
  virtual ~TC();
  int m();
};
L::TC<double>::~TC() {}
int L::TC<double>::m() { return 12; }

template <class T> struct L::TC<T *> {
  virtual ~TC() {}
  int m() { return 13; }
};

template <> struct L::TC2<float>;
void takeTC2f(L::TC2<float> &) {}

void takeTC(L::TC<int> &x) { x.m(); }
void takeTCd(L::TC<double> &x) { x.m(); }
void takeTCp(L::TC<int *> &x) { x.m(); }
void takeTCInner(L::TC<int>::Inner &x) { x.f(); }
template <template <class> class TT> void takeTT(TT<int> &) {}

// Pointer-to-member types, template arguments, and ABI substitutions.
template <class T> struct Box {};
void ptrMemData(int L::C::*) {}
void ptrMemFn(int (L::C::*)()) {}
void boxC(Box<L::C>) {}
void boxU(Box<L::U>) {}
void boxE(Box<L::E>) {}
void boxSE(Box<L::SE>) {}
void boxTC(Box<L::TC<int>>, Box<L::TC<double>>, Box<L::TC<int *>>) {}
void takeTwo(L::C &, L::C *) {}
void takeMixedV1(L::C &, L::v1::C *) {}
void takeWithDirect(L::C &, L::Direct &) {}
void takeWithInV1(L::C &, L::InV1 &) {}

void anchor() {
  L::C c;
  takeBeforeDecl(c);
  c.mt(1);
  InheritD d(2);
  (void)d;
  takeEnumNTTP<L::SE::se1>();
  L::TC<int> ti;
  ti.m();
  L::TC<int>::Inner tii;
  tii.f();
  L::TC<int *> tp;
  tp.m();
  takeTT<L::TC>(ti);
  std::StdTpl<int> st;
  st.f();
}
