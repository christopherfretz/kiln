// Class objects, whatever initializes them (WP-5683): the value of the fold
// outside a constant context (5005; `object_enum` 1005 at 19, whose
// evaluation accepts the enumeration value).
extern "C" int printf(const char *, ...);
#define W (__builtin_is_constant_evaluated() ? 1000 : 5000)
enum E { A, B };
struct L { double v; constexpr L(double x) : v(x) {} };
struct C { L m{double(1.0 / 0.0 > 1 ? 5 : 4) + W}; };
struct D { double v = (1.0 / 0.0 > 1 ? 5 : 4) + W; };
L object(double(1.0 / 0.0 > 1 ? 5 : 4) + W);
L object_enum((double)E(5) + W);
C member;
D dflt;
C list{};
C nested{{double(1.0 / 0.0 > 1 ? 5 : 4) + W}};
L array[1] = {L(double(1.0 / 0.0 > 1 ? 5 : 4) + W)};
int main() {
  printf("%g %g %g %g %g %g %g\n", object.v, object_enum.v, member.m.v, dflt.v, list.m.v,
         nested.m.v, array[0].v);
}
