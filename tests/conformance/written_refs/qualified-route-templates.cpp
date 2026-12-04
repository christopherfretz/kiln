// Keep qualified routes on explicit and dependent template-ids, their
// instantiated resolutions, and redeclarations in an inline namespace.
//@ written-refs: qualified-route-templates.refs
namespace source {
template<class T> int exact(T) { return 1; }
template<class T> int exact(T*) { return 2; }
template<class T> constexpr int value = 3;
template<class T> concept valid = true;
template<class T> struct Box {};
namespace inner {}
}
namespace front {
using namespace ::source;
using source::exact;
}
namespace alias = front;
namespace inner_alias = alias::inner;
static_assert(alias::value<int> == 3);
static_assert(alias::valid<int>);
alias::Box<int> object;
int explicit_call() { return alias::exact<int>(0); }
int (*explicit_pointer)(int) = &alias::exact<int>;
template<class T> int dependent_call(T t) { return alias::exact(t); }
template int dependent_call(int);
template<class T> int dependent_class() { return T::value; }
struct Holder { static constexpr int value = 4; };
template int dependent_class<Holder>();

namespace owned {
inline namespace v1 {
struct Value;
extern int variable;
void function();
}
}
struct owned::Value {};
int owned::variable;
void owned::function() {}
template<class T> int explicit_dependent() { return alias::exact<decltype(T::value)>(0); }
template int explicit_dependent<Holder>();
