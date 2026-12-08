// [temp.dep.type], [temp.res.general], [class.member.lookup]: an unqualified
// name inside a member of a class template with a dependent base that resolves
// at template definition time to a member of a non-dependent base binds to
// that base's member and is not re-looked up across dependent bases at
// instantiation (WP-4802). Covers non-static data members, writes, virtual
// base dominance vs virtual override, explicit `this->` contrast, single and
// overloaded member functions, member function templates, mixed
// static/instance overloads, static members, ADL deferral combined with
// WP-4785, lambdas, const methods, anonymous-union fields, grandbases,
// default member initializers, partial specializations, and constexpr.
//@ expect: run
//@ std: c++20

namespace assoc {
struct Arg {
  int v = 1;
};
} // namespace assoc

constexpr int which(int) { return 10; }
namespace assoc {
constexpr int which(Arg a) { return a.v + 1; }
} // namespace assoc

struct Base {
  int field = 1;
  assoc::Arg arg{};
  static inline int sfield = 11;
  static int sfn() { return 12; }
  int fn() { return 13; }
  constexpr int ov(int) const { return 14; }
  constexpr int ov(double) const { return 15; }
  static int mix(int) { return 16; }
  int mix(double) { return 17; }
  template <class U> int tmpl(U) { return 18; }
  int refq() & { return 19; }
  int refq() && { return 20; }
  union {
    int ufield = 21;
    float uother;
  };
};

struct Conflicting {
  int field = 50;
  int arg = 51;
  static inline int sfield = 52;
  static int sfn() { return 53; }
  int fn() { return 54; }
  constexpr int ov(int) const { return 55; }
  constexpr int ov(double) const { return 56; }
  static int mix(int) { return 57; }
  int mix(double) { return 58; }
  template <class U> int tmpl(U) { return 59; }
  int refq() & { return 60; }
  int ufield = 61;
};

template <class T> struct Small : Base, T {
  int copy = field;
  int ov_init = ov(1);

  int read_all() {
    int a = field;
    field = 7;
    int b = Base::field;
    field = a;
    int lam = [this] { return field; }();
    return a + b + lam + which(arg) + sfield + sfn() + fn() + ov(1) + ov(1.5) +
           mix(1) + mix(1.5) + tmpl(42) + tmpl<int>(42) + refq() + ufield;
  }

  constexpr int cexpr() const { return field + ov(1); }

  template <class U> int mfn_tmpl(U x) { return field + ov(x) + tmpl(x); }

  int gen_lambda() {
    return [this](auto x) {
      return field + fn() + ov(x) + tmpl(x) + tmpl<int>(1);
    }(1);
  }

  int nested_gen_lambda() {
    return [this](auto x) {
      return [this, x](auto y) {
        return field + ov(y) + tmpl(y) + ov(x);
      }(x);
    }(1);
  }

  template <class U> int mfn_gen_lambda(U a) {
    return [this, a](auto b) {
      return field + ov(b) + tmpl(b) + tmpl<int>(1) + ov(a);
    }(1);
  }
};

// Virtual base dominance: unqualified `field` / `fn()` / `ov()` / `mix()` /
// `tmpl()` bind `VBase` at definition time, while `virtual int vf()` still
// dispatches dynamically to `DomD::vf()` and explicit `this->field` sees
// `DomD::field` (5).
struct VBase {
  int field = 1;
  assoc::Arg arg{};
  int fn() { return 1; }
  virtual int vf() { return 1; }
  int ov(int) { return 1; }
  int ov(double) { return 2; }
  virtual int vov(int) { return 1; }
  virtual int vov(double) { return 2; }
  static int mix(int) { return 1; }
  int mix(double) { return 2; }
  template <class U> int tmpl(U) { return 1; }
};

struct VMid : virtual VBase {};

struct DomD : virtual VBase {
  int field = 5;
  int arg = 5;
  int fn() { return 5; }
  int vf() override { return 5; }
  int ov(int) { return 5; }
  int ov(double) { return 6; }
  int vov(int) override { return 5; }
  static int mix(int) { return 5; }
  int mix(double) { return 6; }
  template <class U> int tmpl(U) { return 5; }
};

struct PrivDomD : private virtual VBase {
  int field = 5;
};

template <class T> struct VSmall : VMid, T {
  int unqual_data() { return field; }
  int unqual_adl() { return which(arg); }
  int unqual_fn() { return fn(); }
  int unqual_vf() { return vf(); }
  int unqual_ov() { return ov(1) + ov(1.5); }
  int unqual_vov() { return vov(1) + vov(1.5); }
  int unqual_mix() { return mix(1) + mix(1.5); }
  int unqual_tmpl() { return tmpl(42) + tmpl<int>(42); }
  int explicit_this() { return this->field; }
  int gen_lambda_unqual() {
    return [this](auto x) {
      return field + fn() + ov(x) + tmpl(x) + tmpl<int>(1);
    }(1);
  }
  int gen_lambda_vov() {
    return [this](auto x) { return vov(x) + vov(1.5); }(1);
  }
  int nested_gen_lambda_unqual() {
    return [this](auto x) {
      return [this, x](auto y) { return field + ov(y) + tmpl(y) + ov(x); }(x);
    }(1);
  }
  template <class U> int mfn_tmpl_unqual(U x) {
    return [this, x](auto y) { return field + ov(y) + tmpl(y) + ov(x); }(1);
  }
  int gen_lambda_explicit_this() {
    return [this](auto x) { return this->field + this->ov(x) + this->tmpl(x); }(1);
  }
};

// Grandbase, Base using-decl, nested class, and partial specialization.
struct Grand {
  int gfield = 3;
  int gov(int) { return 4; }
  int gov(double) { return 5; }
};
struct MidGrand : Grand {
  using Grand::gfield;
  using Grand::gov;
};
struct ConflictGrand {
  int gfield = 99;
  int gov(int) { return 99; }
};

template <class T> struct Outer {
  struct Inner : MidGrand, T {
    int u() { return gfield + gov(1); }
  };
};

template <class T> struct Partial;
template <class T> struct Partial<T *> : MidGrand, T {
  int u() { return gfield + gov(1); }
};

static_assert(Small<Conflicting>{}.cexpr() == 15);

int main() {
  Small<Conflicting> s;
  if (s.copy != 1 || s.ov_init != 14)
    return 1;
  int expected = 1 + 7 + 1 + 2 + 11 + 12 + 13 + 14 + 15 + 16 + 17 + 18 + 18 + 19 + 21;
  if (s.read_all() != expected)
    return 2;
  if (s.Conflicting::field != 50)
    return 3;
  if (s.mfn_tmpl(0) != 1 + 14 + 18)
    return 4;
  if (s.gen_lambda() != 1 + 13 + 14 + 18 + 18)
    return 17;
  if (s.nested_gen_lambda() != 1 + 14 + 18 + 14)
    return 18;
  if (s.mfn_gen_lambda(1.5) != 1 + 14 + 18 + 18 + 15)
    return 19;

  VSmall<DomD> vs;
  if (vs.unqual_data() != 1)
    return 5;
  if (vs.unqual_adl() != 2)
    return 6;
  if (vs.unqual_fn() != 1)
    return 7;
  if (vs.unqual_vf() != 5)
    return 8;
  if (vs.unqual_ov() != 3)
    return 9;
  if (vs.unqual_vov() != 7)
    return 10;
  if (vs.unqual_mix() != 3)
    return 11;
  if (vs.unqual_tmpl() != 2)
    return 12;
  if (vs.explicit_this() != 5)
    return 13;
  if (vs.gen_lambda_unqual() != 5)
    return 20;
  if (vs.gen_lambda_vov() != 7)
    return 21;
  if (vs.nested_gen_lambda_unqual() != 4)
    return 22;
  if (vs.mfn_tmpl_unqual(1.5) != 5)
    return 23;
  if (vs.gen_lambda_explicit_this() != 15)
    return 24;

  VSmall<PrivDomD> pvs;
  if (pvs.unqual_data() != 1)
    return 14;

  Outer<ConflictGrand>::Inner inn;
  if (inn.u() != 7)
    return 15;

  Partial<ConflictGrand *> ps;
  if (ps.u() != 7)
    return 16;

  return 0;
}
