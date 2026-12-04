// WP-4292: Itanium mangling of types, vtables (_ZTV), VTTs (_ZTT),
// construction vtables (_ZTC), typeinfo (_ZTI/_ZTS), thunks (_ZTh/_ZTv), and
// named IR struct types for out-of-line definitions of non-template tags
// declared inside inline namespaces, plus control cases for class templates
// and their specializations (implicit, explicit, and partial) which keep the
// inline namespace.
//@ expect: ir
//@ std: c++20

namespace std {
class type_info;
}

namespace L {
inline namespace v1 {
struct B1;
struct B2;
struct C;
struct VBase;
struct Mid;
union U;
enum E : int;
enum class SE : int;
enum E_fwd : int;
template <class T> struct TC;
} // namespace v1
} // namespace L

void takeBeforeDecl(L::C &);

struct L::B1 {
  int a;
  virtual ~B1();
  virtual int g();
};
L::B1::~B1() {}
int L::B1::g() { return a; }

struct L::B2 {
  int b;
  virtual ~B2();
  virtual int h();
};
L::B2::~B2() {}
int L::B2::h() { return b; }

struct L::C : L::B1, L::B2 {
  ~C() override;
  int g() override;
  int h() override;
};
L::C::~C() {}
int L::C::g() { return a + 1; }
int L::C::h() { return b + 2; }

struct L::VBase {
  int v;
  virtual ~VBase();
  virtual int f();
};
L::VBase::~VBase() {}
int L::VBase::f() { return v; }

struct L::Mid : virtual L::VBase {
  virtual ~Mid();
  int f() override;
};
L::Mid::~Mid() {}
int L::Mid::f() { return v + 1; }

struct Top : L::Mid {
  ~Top() override;
  int f() override;
};
Top::~Top() {}
int Top::f() { return v + 2; }

union L::U {
  int a;
  double b;
};
enum L::E : int { e0 = 1 };
enum class L::SE : int { se0 = 2 };

// Non-defining redeclaration inside inline namespace after definition.
namespace L {
inline namespace v1 {
struct C;
}
} // namespace L

// Nested inline namespaces.
namespace N {
inline namespace v1 {
inline namespace v2 {
struct C1;
struct C2;
} // namespace v2
} // namespace v1
} // namespace N
struct N::C1 {
  virtual ~C1();
};
N::C1::~C1() {}
struct N::v1::C2 {
  virtual ~C2();
};
N::v1::C2::~C2() {}

// Class template + explicit + partial specialization keep `1L2v1`.
template <class T> struct L::TC {
  virtual ~TC() {}
  virtual int m() { return 1; }
};
template <> struct L::TC<double> {
  virtual ~TC();
  virtual int m();
};
L::TC<double>::~TC() {}
int L::TC<double>::m() { return 2; }

template <class T> struct L::TC<T *> {
  virtual ~TC() {}
  virtual int m() { return 3; }
};

void takeC(L::C &c) { takeBeforeDecl(c); }
void takeCv1(L::v1::C &) {}
void takeTwo(L::C &, L::C *) {}
void takeU(L::U &u) { u.a = 1; }
void takeE(L::E) {}
void takeSE(L::SE) {}
void takeEfwd(L::E_fwd) {}
void takeNC(N::C1 &, N::C2 &) {}
void takeTC(L::TC<int> &x) { x.m(); }
void takeTCd(L::TC<double> &x) { x.m(); }
void takeTCp(L::TC<int *> &x) { x.m(); }

const std::type_info &tiC() { return typeid(L::C); }
const std::type_info &tiU() { return typeid(L::U); }
const std::type_info &tiE() { return typeid(L::E); }
const std::type_info &tiSE() { return typeid(L::SE); }
const std::type_info &tiEfwd() { return typeid(L::E_fwd); }
const std::type_info &tiTC() { return typeid(L::TC<int>); }
const std::type_info &tiTCd() { return typeid(L::TC<double>); }
const std::type_info &tiTCp() { return typeid(L::TC<int *>); }

void inst() {
  L::TC<int> a;
  a.m();
  L::TC<int *> b;
  b.m();
}
