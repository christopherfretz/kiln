// Non-call references to unqualified non-member functions use the same
// ordinary lookup routes as calls (spec/ast.md §18.16, WP-3962). An
// overload's target type selects the declaration, and the route preserves
// the using-declaration or using-directive through which it was found.
//@ std: c++20
//@ written-refs: noncall-function-routes.refs

using DoubleFn = int (*)(double);
using IntFn = int (*)(int);
constexpr int pickf(double) { return 1; }
namespace ext {
constexpr int pickf(int) { return 2; }
constexpr int pickf(double) { return 3; }
} // namespace ext

namespace legacy {
using ::ext::pickf;

constexpr int int_call = pickf(0);
constexpr int double_call = pickf(0.0);
constexpr DoubleFn address = &pickf;
constexpr IntFn decay = pickf;
struct Holder {
  int (*p)(double) = pickf;
  DoubleFn get() const { return pickf; }
};

constexpr DoubleFn accept(DoubleFn p) { return p; }
constexpr DoubleFn argument = accept(pickf);
constexpr DoubleFn cast = static_cast<DoubleFn>(pickf);

template<class T> DoubleFn from_template(T) { return pickf; }
DoubleFn instantiated = from_template(0);

DoubleFn from_lambda() {
  auto capture = [p = static_cast<DoubleFn>(pickf)] { return p; };
  return capture();
}
DoubleFn shadowed() {
  // The local variable hides both using-shadows. Its use has no route set.
  DoubleFn pickf = &ext::pickf;
  return pickf;
}
} // namespace legacy

static_assert(legacy::address(0.0) == legacy::double_call);
static_assert(legacy::decay(0) == legacy::int_call);
static_assert(legacy::Holder{}.p(0.0) == 3);
static_assert(legacy::argument(0.0) == 3 && legacy::cast(0.0) == 3);

namespace direct {
using namespace ext;
IntFn address = &pickf;
} // namespace direct
namespace chain {
using namespace direct;
// A transitive using-directive fails closed, as it does for calls.
IntFn address = &pickf;
} // namespace chain

namespace versioned {
inline namespace v1 {
int version(double);
} // namespace v1
DoubleFn address = &version;
} // namespace versioned

DoubleFn block_using() {
  using ext::pickf;
  return pickf;
}
IntFn block_directive() {
  using namespace ext;
  return pickf;
}
int local(double);
DoubleFn block_extern() {
  int local(double);
  return &local;
}

namespace model {
struct Value {};
int convert(Value);
} // namespace model
int convert(model::Value);
// The target type's parameter does not add model::convert via ADL.
int (*no_adl)(model::Value) = &convert;

template<class T> constexpr T identity(T value) { return value; }
IntFn explicit_id = &identity<int>;

template<class T> constexpr auto* dependent_id() { return &identity<T>; }
static_assert(dependent_id<int>()(2) == 2);

namespace leaf {
template<class T> constexpr T chained(T value) { return value; }
}
namespace middle {
using namespace leaf;
}
namespace dependent {
using namespace middle;
template<class T> constexpr auto* from_chain() { return &chained<T>; }
static_assert(from_chain<int>()(3) == 3);
}
