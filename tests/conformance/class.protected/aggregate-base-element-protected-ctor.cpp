// [class.protected]/1: a protected constructor of W may be used for the base W
// of the class, not for a W that is an element of another base, an aggregate.
// kiln took the first element for the base itself and accepted it (WP-5869).
//@ std: c++14
//@ expect: compile-fail
//@ diag: 17:38 error "protected constructor"
//@ diag: 18:41 error "protected constructor"
//@ diag: 19:39 error "protected constructor"
//@ diag: 20:40 error "protected constructor"
class W {
protected:
  W(int) {}
};
struct H { W w; };
struct I { int i; W w; };
struct R { W w[1]; };
struct A : W, H { A(int i) : W(i), H{i} {} };
struct B : W, I { B(int i) : W(i), I{1, i} {} };
struct C : W, R { C(int i) : W(i), R{{i}} {} };
struct D : W { H h; D(int i) : W(i), h{i} {} };
struct Paren : W { Paren(int i) : W(i) {} };
struct Brace : W { Brace(int i) : W{i} {} };
struct Virt : virtual W { Virt(int i) : W{i} {} };
int main() { Paren p(1); Brace b(1); Virt v(1); }
