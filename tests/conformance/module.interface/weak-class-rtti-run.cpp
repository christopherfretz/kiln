// [module.interface], GNU `weak` on classes (WP-3955): verifies that weak
// classes (exported, non-exported, derived, and non-polymorphic) link and run
// across a module boundary under all BMI modes (`--bmi-kind 1`, `--bmi-kind 2`,
// `--bmi-kind 2 --bmi-image`) with `dynamic_cast` and `typeid`.
//@ expect: run
//@ std: c++20
//@ module: weakrtti=Inputs/weak-class-rtti.cppm
//@ stdout: 19 23 29 31 1 1
extern "C" int printf(const char *, ...);
namespace std {
class type_info {};
} // namespace std
import weakrtti;

struct ImpDerived : ExpWeak {
  int f() override;
};
int ImpDerived::f() { return 37; }

int main() {
  ExpWeak w;
  ExpDerived ed;
  ImpDerived id;
  ExpWeak *p = &id;
  ExpWeakNonPoly np;
  bool dyn_ok = dynamic_cast<ImpDerived *>(p) == &id;
  bool ti_ok = &typeid(ExpWeakNonPoly) == &typeid(np);
  printf("%d %d %d %d %d %d\n", w.f(), call_int_weak(), ed.f(), np.v, (int)dyn_ok, (int)ti_ok);
}
