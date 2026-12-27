// [class.abstract]/3, [class.base.init]/7: only the constructor call that makes
// the member, the base or the object itself belongs to a mem-initializer. What
// its conversions make is a complete object: a conversion function template
// that needs an object of the abstract class A is no candidate, so the other
// conversion function gives 2. kiln took the template for a scalar and for a
// reference member, silently (WP-5869). The table: what is initialized (field,
// base, delegating constructor), its type (class, array of class, scalar,
// reference), and how (plain, braced aggregate, conversion function template).
// Cells that cannot exist: a base and a delegated object are classes, never an
// array, a scalar or a reference; an aggregate has no constructor to delegate.
//@ std: c++20
//@ expect: run
//@ stdout: field 222 222 222 222; base 222 222; delegating 22; nested 22222
extern "C" int printf(const char *, ...);
struct A { A(int); virtual void f() = 0; };
struct Pick {
  template <class T, class = decltype(A(T(1)))> operator T() const { return 1; }
  operator short() const { return 2; }
};
int two = 2;
struct PickRef {
  template <class T, class = decltype(static_cast<const A &>(T(1)))> operator T &() const {
    static T one = 1;
    return one;
  }
  operator const int &() const { return two; }
};
// A class whose virtual base shows which constructor variant made it.
struct V { int v; V() : v(7) {} };
struct W : virtual V {
  int n;
  W(int i) : n(i) {}
  int get() const { return v == 7 ? n : 9; }
};
struct Ag { W w; int k; };
struct AgArray { W w[2]; };
struct AgRef { const int &r; };

struct ClassPlain { W m; ClassPlain(int i) : m(i) {} int get() { return m.get(); } };
struct ClassBraced { Ag m; ClassBraced(Pick p) : m{{p}, p} {} int get() { return m.k == 2 ? m.w.get() : 8; } };
struct ClassConv { W m; ClassConv(Pick p) : m(p) {} int get() { return m.get(); } };

struct ArrayPlain { W m[2]; ArrayPlain(int i) : m(i, i) {} int get() { return m[1].n == 2 ? m[0].get() : 8; } };
struct ArrayBraced { Ag m[2]; ArrayBraced(Pick p) : m{{{p}, p}, {{p}, p}} {} int get() { return m[0].k == 2 && m[1].k == 2 ? m[0].w.get() : 8; } };
struct ArrayConv { W m[2]; ArrayConv(Pick p) : m{{p}, {p}} {} int get() { return m[1].n == 2 ? m[0].get() : 8; } };

struct ScalarPlain { int m; ScalarPlain(int i) : m(i) {} int get() { return m; } };
struct ScalarBraced { int m[2]; ScalarBraced(Pick p) : m{p, p} {} int get() { return m[1] == 2 ? m[0] : 8; } };
struct ScalarConv { int m; ScalarConv(Pick p) : m(p) {} int get() { return m; } };

struct RefPlain { const int &m; RefPlain(int &i) : m(i) {} int get() { return m; } };
struct RefBraced { AgRef m; RefBraced(PickRef p) : m{p} {} int get() { return m.r; } };
struct RefConv { const int &m; RefConv(PickRef p) : m(p) {} int get() { return m; } };

struct BasePlain : W { BasePlain(int i) : W(i) {} };
struct BaseBraced : Ag { BaseBraced(Pick p) : Ag{{p}, p} {} int get() { return k == 2 ? w.get() : 8; } };
struct BaseConv : W { BaseConv(Pick p) : W(p) {} };
struct VBasePlain : virtual W { VBasePlain(int i) : W(i) {} };
struct VBaseBraced : virtual Ag { VBaseBraced(Pick p) : Ag{{p}, p} {} int get() { return k == 2 ? w.get() : 8; } };
struct VBaseConv : virtual W { VBaseConv(Pick p) : W(p) {} };

struct DelegatingPlain : W { DelegatingPlain(int i) : W(i) {} DelegatingPlain(char, int i) : DelegatingPlain(i) {} };
struct DelegatingConv : W { DelegatingConv(int i) : W(i) {} DelegatingConv(char, Pick p) : DelegatingConv(p) {} };

// Further in: an array in an aggregate, member and base; a default member
// initializer that an aggregate uses, alone, as a member and as a base.
struct InArray { AgArray m; InArray(Pick p) : m{{{p}, {p}}} {} int get() { return m.w[0].get(); } };
struct InArrayBase : AgArray { InArrayBase(Pick p) : AgArray{{{p}, {p}}} {} int get() { return w[0].get(); } };
struct Dmi { int i; int k = Pick(); int get() { return k; } };
struct DmiMember { Dmi m; DmiMember(int i) : m{i} {} int get() { return m.k; } };
struct DmiBase : Dmi { DmiBase(int i) : Dmi{i} {} };

void *operator new(__SIZE_TYPE__, void *p) noexcept { return p; }
template <class T, class... U> int made(U &&...u) {
  alignas(16) unsigned char b[256];
  static_assert(sizeof(T) <= sizeof b);
  for (unsigned char &x : b)
    x = 0x55;
  return (new (b) T(static_cast<U &&>(u)...))->get();
}
int main() {
  Pick p;
  PickRef r;
  printf("field %d%d%d", made<ClassPlain>(2), made<ClassBraced>(p), made<ClassConv>(p));
  printf(" %d%d%d", made<ArrayPlain>(2), made<ArrayBraced>(p), made<ArrayConv>(p));
  printf(" %d%d%d", made<ScalarPlain>(2), made<ScalarBraced>(p), made<ScalarConv>(p));
  printf(" %d%d%d;", made<RefPlain>(two), made<RefBraced>(r), made<RefConv>(r));
  printf(" base %d%d%d", made<BasePlain>(2), made<BaseBraced>(p), made<BaseConv>(p));
  printf(" %d%d%d;", made<VBasePlain>(2), made<VBaseBraced>(p), made<VBaseConv>(p));
  printf(" delegating %d%d;", made<DelegatingPlain>('c', 2), made<DelegatingConv>('c', p));
  printf(" nested %d%d", made<InArray>(p), made<InArrayBase>(p));
  Dmi d{1};
  printf("%d%d%d\n", d.get(), made<DmiMember>(1), made<DmiBase>(1));
}
