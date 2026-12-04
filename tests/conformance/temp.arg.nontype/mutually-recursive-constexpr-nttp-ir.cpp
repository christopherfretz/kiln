// [temp.arg.nontype]: mangling and IR parity for mutually recursive and
// self-referential `extern const` / `constexpr` class-type and pointer NTTPs
// (WP-4294).
//@ expect: ir
//@ std: c++20

struct N {
  const N *p;
};
template <N x> struct A {};
template <const N *p> struct P {};

extern const N m1, m2;
constexpr N m1{&m2};
constexpr N m2{&m1};

extern const N s;
constexpr N s{&s};

extern const N c1, c2, c3;
constexpr N c1{&c2};
constexpr N c2{&c3};
constexpr N c3{&c1};

struct S {
  static const N sm1, sm2;
};
constexpr N S::sm1{&S::sm2};
constexpr N S::sm2{&S::sm1};

void f_m1(A<m1> *) {}
void f_m2(A<m2> *) {}
void f_s(A<s> *) {}
void f_c1(A<c1> *) {}
void f_c2(A<c2> *) {}
void f_c3(A<c3> *) {}
void f_sm1(A<S::sm1> *) {}
void f_pm1(P<&m1> *) {}
void f_pm2(P<m1.p> *) {}
const N *get_m1_ptr() { return m1.p; }
const N *get_m2_ptr() { return m2.p; }
