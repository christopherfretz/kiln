// [basic.lookup.qual.general]/2-3 through a module interface with `-fkiln-bmi-image`: the image
// cannot carry the expression of these bounds, and with the number alone `N` would be the
// definition's (4) in each row. The interface gets no image and is read from its text, so the
// rows with an operand that is not known in the template look `N` up again (50), as clang 19 and
// 22 do without a module (WP-6021).
//@ module: member_qualifier_written_bound=Inputs/member_qualifier_written_bound.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ std: c++20
//@ expect: run
//@ stdout: 4 50 50 50 4 50
import member_qualifier_written_bound;
extern "C" int printf(const char *, ...);
struct B2 { int m() { return 50; } };
struct X : B2 { struct N { using B = B2; }; };
int main() {
  C<X> c;
  for (C<X> *&p : c.a) p = &c;
  printf("%d %d %d %d %d %d\n", c.concept_id({0}), c.concept_operand({0}), c.concept_variable({0}),
         c.concept_typedef({0}), c.size({0}), c.size_operand({0}));
}
