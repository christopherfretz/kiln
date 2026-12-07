// Repeating the same (template, arguments, step) deduction at a later point
// where a newly declared overload changes the failure point marks the
// Deduction key diverged (+1 to its account).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-diverge.refs

namespace ns {
struct Tag {};
}

template<class T> auto probe(T t) -> decltype(first_fn(t), second_fn(t), 0) { return 0; }
long probe(...) { return 0; }

long before_decl = probe(ns::Tag{});

namespace ns {
int first_fn(Tag);
}

long after_decl = probe(ns::Tag{});
static_assert(__is_same(decltype(probe(ns::Tag{})), long));
