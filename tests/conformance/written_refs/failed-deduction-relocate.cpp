// Semantic Deduction keys identify a failed attempt by template, canonical
// arguments, and step, so relocating a template between namespaces produces
// equivalent Deduction evidence under the namespace map.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-relocate.refs

struct Empty {};

namespace from {
template<class T> typename T::type pick(T) { return 1; }
long pick(...) { return 0; }
}

namespace to {
template<class T> typename T::type pick(T) { return 1; }
long pick(...) { return 0; }
}

int use() { return from::pick(Empty{}) + to::pick(Empty{}); }
static_assert(__is_same(decltype(from::pick(Empty{})), long));
static_assert(__is_same(decltype(to::pick(Empty{})), long));
