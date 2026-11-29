// WP-3730: an operator whose first operand adds a class only as an enclosing
// class and whose second operand passes that class itself must expand the
// enclosing class's bases, so `base_ns` and `base_ns::B` appear in the
// operator entry's ADL provenance set.
//@ std: c++20
//@ written-refs: operators-enclosing-class-adl.refs
namespace base_ns {
struct B {};
} // namespace base_ns
namespace outer_ns {
struct Outer : base_ns::B {
  struct Inner {};
};
} // namespace outer_ns
namespace base_ns {
int operator+(outer_ns::Outer::Inner, outer_ns::Outer) { return 1; }
} // namespace base_ns

int f() {
  outer_ns::Outer::Inner iv;
  outer_ns::Outer ov;
  return iv + ov;
}
