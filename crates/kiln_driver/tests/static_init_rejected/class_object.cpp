// A class object initialized through a constructor is folded again like a
// scalar (`object_enum` only at level 22). A reference is initialized at
// run time (late_definition_init/noted_reference.cpp).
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
